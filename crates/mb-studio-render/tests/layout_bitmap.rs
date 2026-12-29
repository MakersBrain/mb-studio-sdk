// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-11 in the layout: `layout_frame` lays a story whose every run
//! is in the built-in bitmap face out in whole dots at the frame's dpi, as
//! v5 and the scene lay it out, and gives its lines, clusters and fit in
//! micrometres. The frames below are at 254 dpi, where a dot is 100 µm and
//! a size of 800 µm is the face's 8 by 8 glyphs at scale 1, cells 800 µm
//! wide, so that each number is easy to check by hand; the corpus's frames
//! are held to the cells their scenes draw.
//!
//! The test reads the converted goldens of `tools/convert-v5`, outside the
//! crate, and needs the parley fork, so the crate archive leaves it out
//! (`Cargo.toml`, `exclude`).

#[path = "support/corpus.rs"]
mod corpus;

use mb_studio_render::layout::{
    Align, ClusterFlags, FontSources, FrameContext, FrameLayout, LayoutError, LayoutErrorCode,
    LineEnd, Overflow, TextEngine, TextFrame, TextOffset, TextRange, VerticalAlign, layout_frame,
};
use mb_studio_render::model::{Container, DocumentLimits, Element, Font, Story, validate};
use mb_studio_render::scene::{Item, SceneOptions, build_page_partial_by_id};
use serde_json::{Value, json};

fn bitmap_font() -> Font {
    serde_json::from_value(json!({
        "id": "bitmap", "family": "Built-in 8x8", "weight": 400, "style": "normal",
        "source": { "builtin": "bitmap-8x8" },
    }))
    .expect("a font")
}

/// A story in the bitmap face at 800 µm unless `defaults` say otherwise,
/// with `runs` when not `null`.
fn story(defaults: Value, text: &str, runs: Value) -> Story {
    let mut merged = json!({ "font": "bitmap", "size": 800 });
    for (key, value) in defaults.as_object().expect("defaults") {
        merged[key] = value.clone();
    }
    let mut story = json!({ "id": "story", "defaults": merged, "text": text });
    if !runs.is_null() {
        story["runs"] = runs;
    }
    serde_json::from_value(story).expect("a story")
}

fn frame(width: u64, height: u64, overflow: Overflow, vertical_align: VerticalAlign) -> TextFrame {
    TextFrame {
        width,
        height,
        inset: 0,
        overflow,
        vertical_align,
    }
}

fn lay_out(
    frame: &TextFrame,
    story: &Story,
    dpi: Option<u16>,
    scale: Option<u16>,
) -> Result<FrameLayout, LayoutError> {
    layout_frame(
        frame,
        story,
        &[bitmap_font()],
        &mut FrameContext {
            engine: &mut TextEngine::new(),
            sources: FontSources {
                store: None,
                resources: &[],
            },
            scale,
            dpi,
        },
    )
}

fn at254(frame: &TextFrame, story: &Story) -> FrameLayout {
    lay_out(frame, story, Some(254), None).expect("the frame lays out")
}

fn offset(byte: u32, utf16: u32) -> TextOffset {
    TextOffset { byte, utf16 }
}

/// Each line's text, as bytes of the story's text.
fn line_texts(laid: &FrameLayout, text: &str) -> Vec<String> {
    laid.story
        .lines()
        .map(|(paragraph, line)| text[line.text.offset_by(paragraph.start).bytes()].to_owned())
        .collect()
}

#[test]
fn a_story_in_the_bitmap_face_needs_a_dpi() {
    let story = story(json!({}), "Mug", Value::Null);
    let frame = frame(4000, 2000, Overflow::WordWrap, VerticalAlign::Top);
    let error = lay_out(&frame, &story, None, None).expect_err("no dpi");
    assert_eq!(error.code, LayoutErrorCode::BitmapNoDpi);
    assert_eq!(error.code.as_str(), "layout.bitmap_no_dpi");
    let error = lay_out(&frame, &story, Some(0), None).expect_err("no dpi");
    assert_eq!(error.code, LayoutErrorCode::BitmapNoDpi);
    // A fixed scale is checked, and otherwise not read.
    let shrink = TextFrame {
        overflow: Overflow::ShrinkToFit,
        ..frame
    };
    let error = lay_out(&shrink, &story, Some(254), Some(0)).expect_err("a scale of 0");
    assert_eq!(error.code, LayoutErrorCode::OutOfRange);
    assert_eq!(
        lay_out(&shrink, &story, Some(254), Some(500)),
        lay_out(&shrink, &story, Some(254), None)
    );
    // Runs that do not join to the text.
    let mut runs = serde_json::to_value(&story).unwrap();
    runs["runs"] = json!([{ "text": "Mu" }]);
    let runs: Story = serde_json::from_value(runs).unwrap();
    let error = lay_out(&frame, &runs, Some(254), None).expect_err("runs");
    assert_eq!(error.code, LayoutErrorCode::StoryRuns);
}

/// Without runs, a frame that does not wrap holds the text's first
/// characters that whole cells fit across its box, a character the face
/// lacks taking its cell, and drops the rest.
#[test]
fn a_line_that_does_not_wrap_keeps_what_whole_cells_hold() {
    let text = "Caf\u{e9} au lait";
    let laid = at254(
        &frame(4000, 2000, Overflow::NoWrap, VerticalAlign::Top),
        &story(json!({}), text, Value::Null),
    );
    // 40 dots hold 5 cells of 8.
    assert_eq!(line_texts(&laid, text), ["Caf\u{e9} "]);
    assert!(laid.overflows);
    let (paragraph, line) = laid.lines().next().unwrap();
    assert_eq!(
        line.text,
        TextRange {
            start: offset(0, 0),
            end: offset(6, 5)
        }
    );
    assert_eq!(
        (line.baseline, line.height, line.width),
        (800.0, 800.0, 4000.0)
    );
    let clusters = &paragraph.layout.clusters;
    assert_eq!(clusters.len(), 5);
    assert_eq!(
        clusters[3].text,
        TextRange {
            start: offset(3, 3),
            end: offset(5, 4)
        }
    );
    assert_eq!((clusters[3].x, clusters[3].advance), (2400.0, 800.0));
    assert!(clusters[3].flags.contains(ClusterFlags::MISSING));
    assert!(clusters[4].flags.contains(ClusterFlags::SPACE));
    assert!(clusters[0].flags.contains(ClusterFlags::WORD_START));
    let span = &paragraph.layout.spans[0];
    assert_eq!(&*span.face, "bitmap-8x8");
    assert_eq!((span.size, span.ascent, span.descent), (800.0, 800.0, 0.0));
    assert!(paragraph.layout.glyphs.is_empty());
}

/// Without runs, a frame that wraps breaks each paragraph at white space,
/// as many characters to a line as whole cells fit, a paragraph's lines
/// after the one before (decision 21 of the E4 stories, story E4-51), and
/// keeps the lines whose baseline is in its box.
#[test]
fn lines_without_runs_wrap_by_characters() {
    let text = "ab  cd\nefghij";
    let laid = at254(
        &frame(3200, 4000, Overflow::WordWrap, VerticalAlign::Top),
        &story(json!({ "lineHeight": 1500 }), text, Value::Null),
    );
    // Four cells to a line: `ab cd` would take five.
    assert_eq!(line_texts(&laid, text), ["ab", "cd", "efgh", "ij"]);
    // One paragraph per line feed.
    assert_eq!(laid.story.paragraphs.len(), 2);
    assert_eq!(laid.story.paragraphs[1].start, offset(7, 7));
    // Lines 12 dots apart, the cell centred: baselines at 10, 22, 34 and
    // 46 dots; the box, 40 dots high, keeps three.
    let baselines: Vec<f32> = laid
        .story
        .lines()
        .map(|(paragraph, line)| paragraph.top + line.baseline)
        .collect();
    assert_eq!(baselines, [1000.0, 2200.0, 3400.0, 4600.0]);
    assert_eq!((laid.kept, laid.dropped()), (3, 1));
    assert!(laid.overflows);
    assert_eq!(laid.story.height, 4800.0);
    let ends: Vec<LineEnd> = laid.story.lines().map(|(_, line)| line.end).collect();
    assert_eq!(
        ends,
        [
            LineEnd::Wrap,
            LineEnd::Paragraph,
            LineEnd::Wrap,
            LineEnd::Paragraph
        ]
    );
    let metrics = laid.metrics();
    assert_eq!(metrics.lines.len(), 3);
    assert_eq!(metrics.lines[2].baseline, 3400.0);
    assert_eq!(metrics.height, 4800.0);
    // Where v5 joins the paragraphs' words with a space, `a b` on one line,
    // each paragraph takes its own.
    let text = "a\nb";
    let laid = at254(
        &frame(3200, 4000, Overflow::WordWrap, VerticalAlign::Top),
        &story(json!({}), text, Value::Null),
    );
    assert_eq!(line_texts(&laid, text), ["a", "b"]);
    // `A\n\nB C`, top-aligned, without a line height: three lines a cell
    // height apart, the empty one too, unwrapped or wrapped in a box wide
    // enough for `A B C`.
    let text = "A\n\nB C";
    for overflow in [Overflow::NoWrap, Overflow::WordWrap] {
        let laid = at254(
            &frame(4000, 4000, overflow, VerticalAlign::Top),
            &story(json!({}), text, Value::Null),
        );
        assert_eq!(line_texts(&laid, text), ["A", "", "B C"]);
        let baselines: Vec<f32> = laid
            .lines()
            .map(|(paragraph, line)| laid.baseline(paragraph, line))
            .collect();
        assert_eq!(baselines, [800.0, 1600.0, 2400.0]);
        let starts: Vec<u32> = laid
            .story
            .paragraphs
            .iter()
            .map(|paragraph| paragraph.start.byte)
            .collect();
        assert_eq!(starts, [0, 2, 3]);
    }
}

/// Without runs, shrink-to-fit steps the glyphs' scale down while the text
/// is wider than the box on one line or a glyph taller than it; the scale
/// is the one kept over the one the size gives.
#[test]
fn shrink_without_runs_steps_the_glyphs_scale() {
    let laid = at254(
        &frame(4000, 1600, Overflow::ShrinkToFit, VerticalAlign::Top),
        &story(json!({ "size": 2400 }), "abcde", Value::Null),
    );
    // A scale of 3, 120 dots wide on one line, shrunk to 1, 40 dots.
    assert_eq!(laid.scale, Some(333));
    assert!(laid.overflows);
    assert_eq!(laid.story.paragraphs[0].layout.spans[0].size, 800.0);
    let fits = at254(
        &frame(4000, 1600, Overflow::ShrinkToFit, VerticalAlign::Top),
        &story(json!({}), "abcde", Value::Null),
    );
    assert_eq!(fits.scale, Some(1000));
    assert!(!fits.overflows);
}

/// Decision 21 of the E4 stories (story E4-51): without runs, shrink-to-fit
/// steps the glyphs' scale down until the widest paragraph fits across, by
/// v5's count of 8 dots a character at the scale, and the lines, one a
/// paragraph, fit down, from the first one's cell top to the last one's
/// baseline, none dropped; a story of one paragraph keeps v5's scale.
#[test]
fn shrink_without_runs_fits_every_paragraph() {
    let shrink = |width: u64, height: u64, defaults: Value, text: &str| {
        at254(
            &frame(width, height, Overflow::ShrinkToFit, VerticalAlign::Top),
            &story(defaults, text, Value::Null),
        )
    };
    let size = json!({ "size": 3200 });
    // A scale of 4. Across 100 dots, six cells fit at a scale of 2, 96
    // dots; down 40 dots, two lines of 16 dots each at 2, 32 dots.
    let laid = shrink(10_000, 4000, size.clone(), "abc\nabcdef");
    assert_eq!(laid.scale, Some(500));
    assert_eq!((laid.kept, laid.dropped()), (2, 0));
    // Down 30 dots, two lines fit at 1 only.
    let laid = shrink(10_000, 3000, size.clone(), "abc\nabcdef");
    assert_eq!(laid.scale, Some(250));
    assert_eq!(laid.kept, 2);
    // One paragraph keeps v5's scale: a glyph of 16 dots fits 30.
    let laid = shrink(10_000, 3000, size.clone(), "abcdef");
    assert_eq!(laid.scale, Some(500));
    // With a line height of 1500, lines 12 x scale dots apart, the cell 2 x
    // scale below its line box's top: at 2 the text is 40 dots tall, from
    // the first cell's top at 4 to the second baseline at 44, and that
    // baseline must lie in the box, 44 dots high, and does; one dot lower
    // drops it, and the scale is 1.
    let tall = json!({ "size": 3200, "lineHeight": 1500 });
    assert_eq!(
        shrink(10_000, 4400, tall.clone(), "abc\nabcdef").scale,
        Some(500)
    );
    assert_eq!(
        shrink(10_000, 4300, tall.clone(), "abc\nabcdef").scale,
        Some(250)
    );
    // An empty paragraph is one line too.
    assert_eq!(shrink(10_000, 3000, size, "abc\n").scale, Some(250));
}

/// Decision 21 of the E4 stories (story E4-51), the review of story E4-51:
/// without runs, each paragraph takes its own alignment and line height,
/// the frame's vertical alignment moves the lines it keeps, and the frame
/// overflows when a paragraph is cut, or shrinks; shrink-to-fit fits a
/// paragraph exactly as wide as the box, and stops at a scale of 1, the
/// widest paragraph cut there.
#[test]
fn paragraphs_without_runs_take_their_own_settings() {
    let mut own = serde_json::to_value(story(json!({}), "ab\nabcd", Value::Null)).expect("JSON");
    own["paragraphs"] = json!([{ "align": "right", "lineHeight": 2000 }, { "align": "center" }]);
    let own: Story = serde_json::from_value(own).expect("a story");
    let placed = |vertical: VerticalAlign| -> Vec<(f32, f32)> {
        let laid = at254(&frame(8000, 4000, Overflow::WordWrap, vertical), &own);
        laid.lines()
            .map(|(paragraph, line)| (line.x, laid.baseline(paragraph, line)))
            .collect()
    };
    // Across 80 dots: `ab`, 16 dots, set right at 64; `abcd`, 32 dots,
    // centred at 24. Down: the first line 16 dots high, its cell centred,
    // its baseline at 12; the second 8 high, its baseline at 24; 24 dots in
    // all, moved 16 dots down at the bottom of the box, 40 dots high, and 8
    // in its middle.
    assert_eq!(
        placed(VerticalAlign::Top),
        [(6400.0, 1200.0), (2400.0, 2400.0)]
    );
    assert_eq!(
        placed(VerticalAlign::Bottom),
        [(6400.0, 2800.0), (2400.0, 4000.0)]
    );
    assert_eq!(
        placed(VerticalAlign::Middle),
        [(6400.0, 2000.0), (2400.0, 3200.0)]
    );

    // A frame that does not wrap cuts `abcdef` to the 4 cells it holds, and
    // overflows, whichever paragraph it is.
    for text in ["abcdef\nab", "ab\nabcdef"] {
        let laid = at254(
            &frame(3200, 4000, Overflow::NoWrap, VerticalAlign::Top),
            &story(json!({}), text, Value::Null),
        );
        assert!(laid.overflows, "{text}");
        assert!(
            line_texts(&laid, text).contains(&"abcd".to_owned()),
            "{text}"
        );
    }
    let fits = at254(
        &frame(3200, 4000, Overflow::NoWrap, VerticalAlign::Top),
        &story(json!({}), "abcd\nab", Value::Null),
    );
    assert!(!fits.overflows);

    let shrink = |width: u64, size: u64, text: &str| {
        at254(
            &frame(width, 10_000, Overflow::ShrinkToFit, VerticalAlign::Top),
            &story(json!({ "size": size }), text, Value::Null),
        )
    };
    // At a scale of 3, `abcd` is 96 dots wide; at 2, 64, as wide as the
    // box: it fits, and the frame, shrunk, overflows.
    let laid = shrink(6400, 2400, "abcd\nab");
    assert_eq!(laid.scale, Some(666));
    assert!(laid.overflows);
    assert_eq!(laid.lines().next().unwrap().1.width, 6400.0);
    // Unshrunk, it does not overflow.
    let laid = shrink(6400, 1600, "abcd\nab");
    assert_eq!(laid.scale, Some(1000));
    assert!(!laid.overflows);
    // Never fitting 40 dots across, it stops at a scale of 1, `abcdefghij`
    // cut to the 5 cells it holds, on one line.
    let text = "abcdefghij\nab";
    let laid = shrink(4000, 1600, text);
    assert_eq!(laid.scale, Some(500));
    assert!(laid.overflows);
    assert_eq!(line_texts(&laid, text), ["abcde", "ab"]);
}

/// With runs, shrink-to-fit steps the largest size down one dot at a time,
/// every run's size scaled alike, until the lines fit the box's width and
/// their line boxes its height.
#[test]
fn shrink_with_runs_steps_the_largest_size() {
    let text = "abcdefg";
    let runs = json!([{ "text": "abcde", "size": 1600 }, { "text": "fg" }]);
    let laid = at254(
        &frame(6000, 1000, Overflow::ShrinkToFit, VerticalAlign::Top),
        &story(json!({}), text, runs.clone()),
    );
    // At 16 dots, 5 cells of 16 and 2 of 8 are 96 dots; at 15, both runs
    // draw at scale 1, 56 dots, as tall as 8: 15 / 16.
    assert_eq!(laid.scale, Some(937));
    assert!(laid.overflows);
    assert_eq!(laid.lines().next().unwrap().1.width, 5600.0);
    // Never fitting a box 40 dots wide, it is laid out at 1 / 16, and the
    // clip cuts its line.
    let laid = at254(
        &frame(4000, 1000, Overflow::ShrinkToFit, VerticalAlign::Top),
        &story(json!({}), text, runs),
    );
    assert_eq!(laid.scale, Some(62));
    assert!(laid.overflows);
}

/// With runs, one paragraph per line feed, spans and clusters per run, and
/// a paragraph's own alignment.
#[test]
fn runs_have_one_paragraph_per_line_feed() {
    let text = "Left\n\nRight";
    let mut story = serde_json::to_value(story(
        json!({}),
        text,
        json!([{ "text": "Left\n" }, { "text": "\nRight", "size": 1600 }]),
    ))
    .unwrap();
    story["paragraphs"] = json!([{}, {}, { "align": "right" }]);
    let story: Story = serde_json::from_value(story).unwrap();
    let laid = at254(
        &frame(8000, 4000, Overflow::NoWrap, VerticalAlign::Top),
        &story,
    );
    assert_eq!(laid.story.paragraphs.len(), 3);
    assert_eq!(line_texts(&laid, text), ["Left", "", "Right"]);
    let third = &laid.story.paragraphs[2];
    assert_eq!(third.start, offset(6, 6));
    assert_eq!(third.first_run, Some(1));
    let line = &third.layout.lines[0];
    // 5 cells of 16 dots, ending on the box's right edge.
    assert_eq!((line.x, line.width), (0.0, 8000.0));
    assert_eq!(third.layout.spans[0].size, 1600.0);
    // The empty paragraph takes the height of the run of its line feed:
    // the second run's, 16 dots.
    let tops: Vec<f32> = laid
        .story
        .paragraphs
        .iter()
        .map(|paragraph| paragraph.top)
        .collect();
    assert_eq!(tops, [0.0, 800.0, 2400.0]);
}

/// An `auto-height` frame keeps every line, placed in its box as stored,
/// and is as tall as the larger of its box and its story plus both insets.
#[test]
fn an_auto_height_frame_keeps_every_line() {
    let story = story(json!({}), "ab cd ef", Value::Null);
    let laid = at254(
        &TextFrame {
            inset: 100,
            ..frame(3200, 1000, Overflow::AutoHeight, VerticalAlign::Middle)
        },
        &story,
    );
    // The content box, 30 by 8 dots, holds 3 cells to a line.
    assert_eq!(laid.story.lines().count(), 3);
    assert_eq!(laid.kept, 3);
    assert_eq!((laid.content.x, laid.content.width), (100.0, 3000.0));
    assert_eq!(laid.content.height, 2400.0);
    assert_eq!((laid.height, laid.frame_height), (2600.0, 2600.0));
    // Middle of the stored box, 8 dots: 8 less 24, halved.
    assert_eq!(laid.top, -800.0);
    assert!(!laid.overflows);
    assert!(!laid.clipped);
    // A box taller than its story keeps its height, as v5 measures it
    // (`auto_height_dots`, `height.max(placement.h)`).
    let story = self::story(json!({}), "ab", Value::Null);
    let laid = at254(
        &frame(3200, 4000, Overflow::AutoHeight, VerticalAlign::Top),
        &story,
    );
    assert_eq!((laid.height, laid.frame_height), (800.0, 4000.0));
}

/// The rows font8x8 gives `character`.
fn rows(character: char) -> Option<[u8; 8]> {
    font8x8::UnicodeFonts::get(&font8x8::BASIC_FONTS, character)
}

/// Each piece carries what its cells are drawn with (story E4-14, decision
/// 19 of the E4 stories), as the scene draws them: the dot, its x and its
/// line's baseline in whole dots, its run's scale, its cells' advance with
/// the letter spacing, the slant of an italic run and the underline of an
/// underlined one, `scale` dots thick, and each character's rows, none for
/// one outside ASCII, which is a piece of its own. A story with runs has a
/// paragraph per line feed, and each line's pieces carry the cells of their
/// own paragraph.
#[test]
fn each_piece_carries_its_cells() {
    let text = "Ab c\u{e9}d";
    let laid = at254(
        &frame(20_000, 2000, Overflow::NoWrap, VerticalAlign::Top),
        &story(
            json!({}),
            text,
            json!([
                { "text": "Ab ", "size": 1600, "letterSpacing": 200 },
                { "text": "c\u{e9}d", "italic": true, "underline": true },
            ]),
        ),
    );
    let metrics = laid.metrics();
    let pieces = &metrics.lines[0].pieces;
    let drawn: Vec<_> = pieces
        .iter()
        .map(|piece| {
            let bitmap = piece.bitmap.as_ref().expect("a piece in the face");
            assert_eq!(bitmap.dot, 100.0);
            assert_eq!(bitmap.baseline, 16);
            assert_eq!(metrics.lines[0].baseline, 1600.0);
            (
                piece.x,
                bitmap.x,
                piece.missing,
                bitmap.scale,
                bitmap.advance,
                bitmap.slant,
                bitmap.underline,
                bitmap.cells.clone(),
            )
        })
        .collect();
    assert_eq!(
        drawn,
        [
            // Cells of 16 dots and 2 of spacing.
            (
                0.0,
                0,
                false,
                2,
                18,
                0,
                None,
                vec![rows('A'), rows('b'), rows(' ')]
            ),
            (5400.0, 54, false, 1, 8, 213, Some(1), vec![rows('c')]),
            (6200.0, 62, true, 1, 8, 213, Some(1), vec![None]),
            (7000.0, 70, false, 1, 8, 213, Some(1), vec![rows('d')]),
        ]
    );
    assert_eq!(rows(' '), Some([0; 8]));
    assert_eq!(rows('\u{e9}'), None);
    // The layout keeps them with its dpi, its runs and its clusters.
    let bitmap = laid.bitmap.as_ref().unwrap();
    assert_eq!(bitmap.dpi, 254);
    assert_eq!(bitmap.runs.len(), 2);
    assert_eq!(bitmap.cells.len(), 1);
    assert_eq!(bitmap.cells[0].len(), 6);

    // Two paragraphs, a run each but for the line feed: the second line's
    // piece has the second paragraph's cells, drawn as its run draws them,
    // and its own baseline.
    let laid = at254(
        &frame(20_000, 4000, Overflow::NoWrap, VerticalAlign::Top),
        &story(
            json!({}),
            "Ab\ncd",
            json!([
                { "text": "Ab\n", "size": 1600 },
                { "text": "cd", "underline": true },
            ]),
        ),
    );
    let metrics = laid.metrics();
    let drawn: Vec<_> = metrics
        .lines
        .iter()
        .map(|line| {
            assert_eq!(line.pieces.len(), 1);
            let bitmap = line.pieces[0].bitmap.as_ref().unwrap();
            (
                line.pieces[0].run,
                bitmap.x,
                bitmap.baseline,
                bitmap.scale,
                bitmap.underline,
                bitmap.cells.clone(),
            )
        })
        .collect();
    assert_eq!(
        drawn,
        [
            (Some(0), 0, 16, 2, None, vec![rows('A'), rows('b')]),
            (Some(1), 0, 24, 1, Some(1), vec![rows('c'), rows('d')]),
        ]
    );
    let bitmap = laid.bitmap.as_ref().unwrap();
    assert_eq!(bitmap.cells.len(), 2);
}

/// Without runs, the defaults draw the cells, at the scale shrink-to-fit
/// keeps; and where a frame that wraps sets one space for the white space
/// between two words, or for a carriage return, that space is one cell that
/// lights nothing, as the scene draws it, though the piece's text covers
/// all of that white space.
#[test]
fn a_story_without_runs_draws_its_defaults_cells() {
    let text = "ab  cd\ref";
    let laid = at254(
        &frame(8000, 2000, Overflow::WordWrap, VerticalAlign::Top),
        &story(json!({ "italic": true }), text, Value::Null),
    );
    let metrics = laid.metrics();
    assert_eq!(metrics.lines.len(), 1);
    let piece = &metrics.lines[0].pieces[0];
    assert_eq!(metrics.lines[0].pieces.len(), 1);
    assert_eq!((piece.text.start.utf16, piece.text.end.utf16), (0, 9));
    let bitmap = piece.bitmap.as_ref().unwrap();
    assert_eq!((bitmap.scale, bitmap.advance, bitmap.slant), (1, 8, 213));
    assert_eq!(bitmap.underline, None);
    let characters: Vec<Option<[u8; 8]>> = "ab cd ef".chars().map(rows).collect();
    assert_eq!(bitmap.cells, characters);
    // A scale of 3 shrunk to 1: its cells are drawn at 1.
    let laid = at254(
        &frame(4000, 1600, Overflow::ShrinkToFit, VerticalAlign::Top),
        &story(
            json!({ "size": 2400, "underline": true }),
            "abcde",
            Value::Null,
        ),
    );
    let metrics = laid.metrics();
    let bitmap = metrics.lines[0].pieces[0].bitmap.as_ref().unwrap();
    assert_eq!(
        (bitmap.scale, bitmap.advance, bitmap.underline),
        (1, 8, Some(1))
    );
    assert_eq!(bitmap.cells.len(), 5);
}

/// `justify` sets a story's lines left, as v5 could not justify them, and
/// its paragraphs report the alignment their lines are placed by: `Left`.
#[test]
fn a_justified_story_is_set_left() {
    let text = "ab cd ef";
    let frame = frame(2400, 4000, Overflow::WordWrap, VerticalAlign::Top);
    let plain = story(json!({ "align": "justify" }), text, Value::Null);
    let runs = story(
        json!({ "align": "justify" }),
        text,
        json!([{ "text": text }]),
    );
    for story in [plain, runs] {
        let laid = at254(&frame, &story);
        assert_eq!(line_texts(&laid, text), ["ab", "cd", "ef"]);
        for (paragraph, line) in laid.story.lines() {
            assert_eq!(paragraph.layout.align, Align::Left);
            assert_eq!(line.x, 0.0);
        }
    }
}

/// Every text frame in the bitmap face of the goldens: the cells its scene
/// draws are those of its layout's kept lines, each character with a glyph
/// in its cell, standing on its line's baseline.
#[test]
fn the_corpus_s_frames_lay_out_the_cells_their_scenes_draw() {
    let mut checked = 0;
    for name in corpus::names() {
        let document = validate(
            corpus::golden_bytes(&name),
            Container::Flat,
            &DocumentLimits::default(),
        )
        .unwrap_or_else(|errors| panic!("{name}: {errors:?}"));
        let Some(profile) = document
            .outputs
            .iter()
            .find(|profile| profile.dpi.is_some())
        else {
            continue;
        };
        let dpi = u16::try_from(profile.dpi.unwrap()).unwrap();
        for page in &document.pages {
            let (scene, _) = build_page_partial_by_id(
                &document,
                page.id.as_str(),
                profile.id.as_str(),
                &SceneOptions::default(),
            )
            .unwrap_or_else(|error| panic!("{name}: {error}"));
            for item in &scene.items {
                let Item::Group(group) = item else { continue };
                let texts: Vec<_> = group
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::BitmapText(text) => Some(text),
                        _ => None,
                    })
                    .collect();
                let Some(first) = texts.first() else { continue };
                let element = &page.elements[group.element.unwrap()];
                let Element::Text { story, .. } = element else {
                    panic!("{name}: bitmap text of a {element:?}")
                };
                let story = document
                    .stories
                    .iter()
                    .find(|candidate| candidate.id == *story)
                    .unwrap();
                let frame = TextFrame::of(element).unwrap();
                let laid = layout_frame(
                    &frame,
                    story,
                    &document.fonts,
                    &mut FrameContext {
                        engine: &mut TextEngine::new(),
                        sources: FontSources {
                            store: None,
                            resources: &document.resources,
                        },
                        scale: None,
                        dpi: Some(dpi),
                    },
                )
                .unwrap_or_else(|error| panic!("{name}: {error}"));
                let clip = first.clip.unwrap();
                let dots = |micrometres: f32| {
                    (f64::from(micrometres) * f64::from(dpi) / 25_400.0).round() as i64
                };
                let mut drawn: Vec<(i64, i64)> = texts
                    .iter()
                    .flat_map(|text| {
                        text.cells
                            .iter()
                            .map(move |cell| (cell.x - clip.x, cell.y - clip.y))
                    })
                    .collect();
                let mut laid_out = Vec::new();
                for (paragraph, line) in laid.lines() {
                    let layout = &paragraph.layout;
                    let baseline = dots(laid.top + paragraph.top + line.baseline);
                    for cluster in
                        &layout.clusters[line.clusters.start as usize..line.clusters.end as usize]
                    {
                        // A story that mixes the face with an outline face
                        // draws its outline clusters as glyphs (story E4-51).
                        let span = &layout.spans[cluster.span as usize];
                        if span.face.as_ref() != "bitmap-8x8" {
                            continue;
                        }
                        let text =
                            &story.text.as_str()[cluster.text.offset_by(paragraph.start).bytes()];
                        let character = text.chars().next().unwrap();
                        let lit = font8x8::UnicodeFonts::get(&font8x8::BASIC_FONTS, character)
                            .is_some_and(|rows| rows.iter().any(|row| *row != 0));
                        if lit {
                            let size = span.size;
                            laid_out.push((dots(cluster.x), baseline - dots(size)));
                        }
                    }
                }
                drawn.sort_unstable();
                laid_out.sort_unstable();
                assert_eq!(drawn, laid_out, "{name}: {}", story.id.as_str());
                checked += 1;
            }
        }
    }
    // Every frame in the face that the goldens' scenes draw, through each
    // golden's first profile with a dpi, in 14 goldens (see
    // `tests/scene_corpus.rs`): all of them but a hidden one in `groups` and
    // the two in the zones of `groups` below its page, whose cells cannot
    // show on it. The one set on a path in `text` is among them: story E4-13
    // sets a story in the face straight in its frame (E1 decision T8), so it
    // falls through to the face's own arm. So are the three that mix the
    // face with an outline face, `runs` and `runs-shared-face` in `text` and
    // `shared-face` in `resources`, whose cells story E4-51 lays out.
    assert_eq!(checked, 36);
}
