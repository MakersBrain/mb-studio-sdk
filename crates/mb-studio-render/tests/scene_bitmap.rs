// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-11 in the scene: a text frame whose every run is in the built-in
//! bitmap face becomes [`BitmapText`] items on whole dots, which give
//! the dots v5 prints for it. `tests/scene_corpus.rs` holds the goldens'
//! text to v5's dots; this test holds the label of `fixtures/v6/valid` and a
//! sampler of every setting the face reads to them, and checks what the
//! projection cannot hand v5: the inset, a paragraph's own settings, a
//! profile without a dpi (decision 20 of the E4 stories) and a story that
//! mixes faces. It holds the page's bounds to v5's too: the cells the scene
//! leaves out print nothing in v5, those it keeps reach each edge, and it
//! refuses a glyph exactly where v5 does.
#![cfg(all(feature = "model", feature = "v5"))]

#[cfg(feature = "pdf")]
#[allow(dead_code)]
mod pdf_support;
mod scene_support;

use std::path::Path;

use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::project::{ProjectOptions, project_page};
use mb_studio_render::scene::{
    BitmapCell, BitmapText, Colour, DotClip, DotRect, PageScene, SceneErrorCode, SceneOptions,
    build_page_by_id, build_page_partial_by_id,
};
use mb_studio_render::v5::limits::ProcessingLimits;
use mb_studio_render::v5::render::{self, RenderError};
use serde_json::{Value, json};

use scene_support::text::against_v5::{differences, with_overflow};
use scene_support::text::bitmap_texts;

fn read_value(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/v6/valid")
        .join(name);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn validated(value: Value) -> StudioDocument {
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// A 203 dpi thermal page 100 by 80 mm holding a text frame per entry of
/// `frames`: its box, its overflow, its vertical alignment and its story's
/// defaults, text and runs (`null` for none), each frame's other fields
/// from `extra`.
fn document(frames: &[(Value, &str, &str, Value, &str, Value)], extra: &[Value]) -> Value {
    let mut elements = Vec::new();
    let mut stories = Vec::new();
    for (index, (transform, overflow, vertical, defaults, text, runs)) in frames.iter().enumerate()
    {
        let mut element = json!({
            "id": format!("t{index}"),
            "type": "text",
            "transform": transform,
            "story": format!("s{index}"),
            "overflow": overflow,
            "verticalAlign": vertical,
        });
        if let Some(Value::Object(fields)) = extra.get(index) {
            for (key, value) in fields {
                element[key] = value.clone();
            }
        }
        elements.push(element);
        let mut merged = json!({ "font": "f-builtin", "size": 3000 });
        for (key, value) in defaults.as_object().unwrap() {
            merged[key] = value.clone();
        }
        let mut story = json!({ "id": format!("s{index}"), "defaults": merged, "text": text });
        if !runs.is_null() {
            story["runs"] = runs.clone();
        }
        stories.push(story);
    }
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "bitmap-sampler",
        "title": "Bitmap sampler",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": { "unit": "mm" },
        "pages": [{ "id": "p1", "size": { "width": 100000, "height": 80000 }, "elements": elements }],
        "stories": stories,
        "fonts": [
            {
                "id": "f-builtin", "family": "Built-in 8x8", "weight": 400, "style": "normal",
                "source": { "builtin": "bitmap-8x8" },
            },
        ],
        "outputs": [
            {
                "id": "o-thermal", "name": "Thermal", "kind": "thermal", "colour": { "space": "mono" }, "dpi": 203,
                "raster": { "dither": "threshold", "threshold": 128 },
                "printer": { "model": "m110" },
            },
            { "id": "o-pdf", "name": "PDF", "kind": "pdf", "colour": { "space": "srgb" } },
        ],
    })
}

fn at(x: i64, y: i64, width: i64, height: i64) -> Value {
    json!({ "x": x, "y": y, "width": width, "height": height })
}

/// Every setting the bitmap face reads, in frames the projection hands v5.
/// A text without runs holds no line feed, which starts a paragraph where
/// v5 keeps it on its line (decision 21 of the E4 stories, story E4-51): a
/// carriage return stands in it, which both print as v5 does, an empty cell
/// or the white space between two words.
fn sampler() -> Value {
    let wrap = "Words that wrap over lines,\rwith a carriage return and a verylongwordthatbreaks.";
    let frames = vec![
        // Text without runs: v5's `text`.
        (
            at(2000, 2000, 30000, 6000),
            "no-wrap",
            "top",
            json!({}),
            "No wrap: the cells past the box are lost\rwith the carriage return",
            Value::Null,
        ),
        (
            at(34000, 2000, 30000, 14000),
            "word-wrap",
            "middle",
            json!({
                "align": "center", "letterSpacing": 200, "lineHeight": 1500, "italic": true,
                "underline": true, "color": "#555555",
            }),
            wrap,
            Value::Null,
        ),
        (
            at(66000, 2000, 30000, 7000),
            "word-wrap",
            "bottom",
            json!({ "align": "right", "size": 2500 }),
            wrap,
            Value::Null,
        ),
        (
            at(2000, 10000, 30000, 2000),
            "shrink-to-fit",
            "middle",
            json!({ "size": 6000, "align": "center" }),
            "Shrunk to fit its box",
            Value::Null,
        ),
        (
            at(2000, 14000, 30000, 3000),
            "clip",
            "top",
            json!({ "letterSpacing": -300, "italic": true }),
            "Clip, letters overlapping",
            Value::Null,
        ),
        (
            at(66000, 12000, 30000, 4000),
            "auto-height",
            "middle",
            json!({ "size": 2000 }),
            wrap,
            Value::Null,
        ),
        (
            at(2000, 20000, 30000, 6000),
            "no-wrap",
            "middle",
            json!({ "align": "center" }),
            "Caf\u{e9} \u{d7} 3, no glyph",
            Value::Null,
        ),
        // Text with runs: v5's `runs.rs`.
        (
            at(34000, 20000, 30000, 12000),
            "shrink-to-fit",
            "middle",
            json!({ "align": "center", "lineHeight": 1100, "size": 5000 }),
            "Speckled mug\nStoneware, 350 ml, and more",
            json!([
                { "text": "Speckled " },
                { "text": "mug", "color": "#808080", "underline": true },
                { "text": "\nStoneware, 350 ml", "size": 3000, "italic": true },
                { "text": ", and more", "size": 3000, "letterSpacing": 300, "color": "#ff0000" },
            ]),
        ),
        (
            at(66000, 20000, 30000, 16000),
            "word-wrap",
            "top",
            json!({ "align": "right", "lineHeight": 1300 }),
            "Runs that wrap   with spaces\n\nafter an empty paragraph, averyveryverylongword",
            json!([
                { "text": "Runs that wrap   " },
                { "text": "with spaces\n\nafter", "size": 4000, "underline": true },
                { "text": " an empty paragraph, averyveryverylongword", "italic": true },
            ]),
        ),
        (
            at(2000, 30000, 30000, 6000),
            "auto-height",
            "bottom",
            json!({ "letterSpacing": 100 }),
            "Auto height runs over the box, which v5 does not clip below",
            json!([
                { "text": "Auto height runs over the box, ", "size": 4000 },
                { "text": "which v5 does not clip below", "color": "#404040" },
            ]),
        ),
        (
            at(34000, 36000, 30000, 4000),
            "clip",
            "middle",
            json!({ "italic": true, "letterSpacing": -1200, "size": 4000 }),
            "ABCDEF",
            json!([
                { "text": "AB" },
                { "text": "CD", "color": "#808080" },
                { "text": "EF", "color": "#000000" },
            ]),
        ),
        (
            at(66000, 40000, 30000, 10000),
            "no-wrap",
            "bottom",
            json!({}),
            "First line\nSecond, larger\nThird",
            json!([
                { "text": "First line\n" },
                { "text": "Second, larger", "size": 5000 },
                { "text": "\nThird" },
            ]),
        ),
        (
            at(2000, 40000, 30000, 8000),
            "word-wrap",
            "top",
            json!({ "size": 4000 }),
            "Translucent text at half opacity",
            Value::Null,
        ),
        // Cut by the box on the left: a line with runs, right-aligned and
        // wider than its box; a cell wider than its box, centred.
        (
            at(40000, 52000, 20000, 4000),
            "no-wrap",
            "top",
            json!({ "align": "right" }),
            "Cut on the left",
            json!([{ "text": "Cut on the " }, { "text": "left", "italic": true }]),
        ),
        (
            at(64000, 52000, 3000, 6000),
            "no-wrap",
            "top",
            json!({ "size": 4000, "align": "center" }),
            "W",
            Value::Null,
        ),
        // Cut by the box at the bottom: a box lower than its cells, its
        // underlines wholly below it.
        (
            at(2000, 58000, 30000, 2000),
            "clip",
            "top",
            json!({ "italic": true, "underline": true }),
            "Cut at the bottom",
            Value::Null,
        ),
        (
            at(34000, 58000, 30000, 2000),
            "clip",
            "top",
            json!({}),
            "Runs cut at the bottom",
            json!([
                { "text": "Runs cut ", "underline": true },
                { "text": "at the bottom", "italic": true },
            ]),
        ),
    ];
    let mut extra = vec![json!({}); frames.len()];
    extra[12] = json!({ "opacity": 500 });
    document(&frames, &extra)
}

/// The label of `fixtures/v6/valid` and the sampler: their text, drawn from
/// the scene over the blank page v5 prints, gives the dots v5 prints.
#[test]
fn bitmap_text_prints_v5_s_dots() {
    for (name, value, page, profile) in [
        (
            "label-thermal",
            read_value("label-thermal.json"),
            "p1",
            "o-m110",
        ),
        ("sampler", sampler(), "p1", "o-thermal"),
    ] {
        let document = validated(value);
        let (dots, scene, inked) = differences(&document, page, profile);
        assert!(inked > 0, "{name}");
        assert!(!bitmap_texts(&scene).is_empty(), "{name}");
        assert!(
            dots.is_empty(),
            "{name}: {} dots differ, first {:?}",
            dots.len(),
            &dots[..dots.len().min(5)]
        );
    }
}

/// Decision 21's criterion for story E4-51: each frame of the sampler and
/// of the label of `fixtures/v6/valid` whose text has no line feed gives
/// the items story E4-11 gives it, the dots v5 prints, in every overflow
/// mode. Their frames whose text has one have runs, laid out one paragraph
/// per line feed by v5 too, and keep their own mode.
#[test]
fn text_without_a_line_feed_prints_v5_s_dots_in_every_overflow_mode() {
    let sampler = validated(sampler());
    let label = validated(read_value("label-thermal.json"));
    // What the sampler draws in each mode.
    let mut drawn = Vec::new();
    for overflow in [
        "no-wrap",
        "word-wrap",
        "clip",
        "shrink-to-fit",
        "auto-height",
    ] {
        for (name, document, page, profile) in [
            ("sampler", &sampler, "p1", "o-thermal"),
            ("label-thermal", &label, "p1", "o-m110"),
        ] {
            let document = with_overflow(document, overflow);
            let (dots, scene, inked) = differences(&document, page, profile);
            assert!(inked > 0, "{name} {overflow}");
            assert!(!bitmap_texts(&scene).is_empty(), "{name} {overflow}");
            assert!(
                dots.is_empty(),
                "{name} {overflow}: {} dots differ, first {:?}",
                dots.len(),
                &dots[..dots.len().min(5)]
            );
            if name == "sampler" {
                drawn.push(serde_json::to_string(&bitmap_texts(&scene)).unwrap());
            }
        }
    }
    // `clip` draws as `no-wrap` does, every frame but an `auto-height` one
    // clipped to its box, as v5 draws them; every other mode draws its own.
    assert_eq!(drawn[0], drawn[2]);
    let distinct: std::collections::BTreeSet<&String> = drawn.iter().collect();
    assert_eq!(distinct.len(), 4);
}

/// The sampler's items: one per colour, scale and slant of each frame's
/// lines, in v5's passes, each clipped to its box in dots, and unclipped
/// below in an `auto-height` frame.
#[test]
fn bitmap_text_items_carry_their_scale_slant_rules_and_clip() {
    let document = validated(sampler());
    let scene = build_page_by_id(&document, "p1", "o-thermal", &SceneOptions::default()).unwrap();
    let texts = bitmap_texts(&scene);
    let of = |element: usize| -> Vec<&BitmapText> {
        texts
            .iter()
            .filter(|(index, _)| *index == element)
            .map(|(_, text)| *text)
            .collect()
    };
    // A dot at 203 dpi.
    assert!(texts.iter().all(|(_, text)| text.dot == 125.123));
    // Word wrap, italic and underlined, in one grey: one item; 3 mm is 24
    // dots, a scale of 3.
    let [wrapped] = of(1)[..] else {
        panic!("{:?}", of(1))
    };
    assert_eq!((wrapped.scale, wrapped.slant), (3, 213));
    assert_eq!(wrapped.colour, Colour::from_hex("#555555").unwrap());
    assert!(!wrapped.rules.is_empty());
    let clip = wrapped.clip.unwrap();
    assert!(clip.height.is_some());
    // Shrink-to-fit without runs: 6 mm is 48 dots, a scale of 6, shrunk
    // until its 21 cells fit 30 mm, 240 dots, on one line: a scale of 1.
    let [shrunk] = of(3)[..] else {
        panic!("{:?}", of(3))
    };
    assert_eq!(shrunk.scale, 1);
    // Auto-height: not clipped below.
    for text in of(5).into_iter().chain(of(9)) {
        assert_eq!(text.clip.unwrap().height, None);
    }
    // The runs of different greys, overlapping: black then grey, v5's
    // passes in order of first use, the third run joining the first pass.
    let passes: Vec<String> = of(10).iter().map(|text| text.colour.hex()).collect();
    assert_eq!(passes, ["#000000", "#808080"]);
    // The translucent frame's alpha.
    assert!(of(12).iter().all(|text| text.alpha == 500));
    // Every scene reads back from its JSON form.
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

/// The inset, which the projection refuses, shrinks the box the face is
/// laid out in and clips nothing (decision 22 of the E4 stories): a frame
/// with an inset lays out the cells and rules of a frame of its content
/// box, and is clipped at its own box, as that box is without an inset; a
/// line wider than its content box draws into the inset and is cut at the
/// frame's box.
#[test]
fn the_inset_lays_the_face_out_in_the_content_box_and_clips_at_the_box() {
    let frames = |box_: Value, inset: i64, overflow: &str, text: &str, runs: Value| {
        let frames = vec![(box_, overflow, "middle", json!({}), text, runs)];
        validated(document(&frames, &[json!({ "inset": inset })]))
    };
    let items = |document: &StudioDocument| {
        let scene =
            build_page_by_id(document, "p1", "o-thermal", &SceneOptions::default()).unwrap();
        bitmap_texts(&scene)
            .into_iter()
            .map(|(_, text)| text.clone())
            .collect::<Vec<_>>()
    };
    let words = "Inset words that wrap in the content box";
    let wrapped =
        |box_: Value, inset: i64| items(&frames(box_, inset, "word-wrap", words, Value::Null));
    let inset = wrapped(at(10000, 10000, 30000, 12000), 2000);
    let content = wrapped(at(12000, 12000, 26000, 8000), 0);
    let whole = wrapped(at(10000, 10000, 30000, 12000), 0);
    assert!(!inset.is_empty());
    for ((inset, content), whole) in inset.iter().zip(&content).zip(&whole) {
        assert_eq!(
            (&inset.cells, &inset.rules),
            (&content.cells, &content.rules)
        );
        assert_eq!(inset.clip, whole.clip);
        assert_ne!(inset.clip, content.clip);
    }
    // A line with runs that does not wrap, past its content box: at 203
    // dpi the frame's box is dots 80 to 320 across and its content box 96
    // to 304, so the cells draw from 304 to 320, in the inset, and nothing
    // from 320 on.
    let line = "MMMMMMMMMMMMMMMMMMMM";
    let past = items(&frames(
        at(10000, 30000, 30000, 6000),
        2000,
        "no-wrap",
        line,
        json!([{ "text": line }]),
    ));
    let clip = past[0].clip.unwrap();
    assert_eq!((clip.x, clip.width), (80, 240));
    assert!(past[0].cells.iter().any(|cell| cell.x + 24 > 320));
    let rectangles: Vec<DotRect> = past.iter().flat_map(BitmapText::rectangles).collect();
    assert!(
        rectangles
            .iter()
            .any(|rectangle| rectangle.x < 320 && rectangle.x + rectangle.width > 304)
    );
    assert!(
        rectangles
            .iter()
            .all(|rectangle| rectangle.x + rectangle.width <= 320)
    );
}

/// Decision 21 of the E4 stories (story E4-51): a text without runs has one
/// paragraph per line feed. In a top-aligned frame without a line height,
/// `A\n\nB C` gives three lines, `A`, an empty one and `B C`, one cell
/// height apart, each with the cells v5 prints for its paragraph alone, in
/// a `no-wrap` frame and in a `word-wrap` frame wide enough for `A B C`.
#[test]
fn a_line_feed_without_runs_starts_a_paragraph() {
    for overflow in ["no-wrap", "word-wrap"] {
        // 40 mm is 320 dots, 13 cells of 24 at 3 mm, a scale of 3.
        let frames = ["A\n\nB C", "A", "B C"].map(|text| {
            let box_ = at(10000, 10000, 40000, 12000);
            (box_, overflow, "top", json!({}), text, Value::Null)
        });
        // The paragraphs alone, each in a frame of its own, print v5's dots.
        let alone = validated(document(&frames[1..], &[]));
        let (dots, _, inked) = differences(&alone, "p1", "o-thermal");
        assert!(inked > 0, "{overflow}");
        assert!(dots.is_empty(), "{overflow}: {dots:?}");
        let document = validated(document(&frames, &[]));
        let scene =
            build_page_by_id(&document, "p1", "o-thermal", &SceneOptions::default()).unwrap();
        let texts = bitmap_texts(&scene);
        let cells = |element: usize| -> Vec<BitmapCell> {
            texts
                .iter()
                .filter(|(index, _)| *index == element)
                .flat_map(|(_, text)| text.cells.clone())
                .collect()
        };
        let [(_, story)] = texts
            .iter()
            .filter(|(index, _)| *index == 0)
            .copied()
            .collect::<Vec<_>>()[..]
        else {
            panic!("one item: {texts:?}");
        };
        assert_eq!(story.scale, 3);
        // `A` where it stands alone, `B C` two lines of 24 dots lower.
        let mut expected = cells(1);
        expected.extend(cells(2).into_iter().map(|cell| BitmapCell {
            y: cell.y + 48,
            ..cell
        }));
        assert_eq!(cells(0), expected, "{overflow}");
        assert_eq!(cells(0).len(), 3, "{overflow}");
    }
}

/// A paragraph's own alignment, which v5 could not hold, sets the lines of
/// a story with runs: here the second paragraph ends on the box's right.
#[test]
fn a_paragraph_s_own_alignment_sets_its_lines() {
    let frames = vec![(
        at(10000, 10000, 40000, 12000),
        "no-wrap",
        "top",
        json!({}),
        "Left\nRight",
        json!([{ "text": "Left\nRight" }]),
    )];
    let mut value = document(&frames, &[]);
    value["stories"][0]["paragraphs"] = json!([{}, { "align": "right" }]);
    let document = validated(value);
    let scene = build_page_by_id(&document, "p1", "o-thermal", &SceneOptions::default()).unwrap();
    let [(_, text)] = bitmap_texts(&scene)[..] else {
        panic!("one item");
    };
    let clip = text.clip.unwrap();
    let cells: Vec<&BitmapCell> = text.cells.iter().collect();
    // `Left`, then `Right`: 3 mm is 24 dots, a scale of 3, cells of 24.
    assert_eq!(cells.len(), 9);
    assert_eq!(cells[0].x, clip.x);
    assert_eq!(cells[8].x + 24, clip.x + clip.width);
}

/// The scene of page `p1` of `document` through `profile`, drawn whole.
fn scene(document: &StudioDocument, profile: &str, dpi: Option<u16>) -> PageScene {
    build_page_by_id(
        document,
        "p1",
        profile,
        &SceneOptions {
            dpi,
            ..SceneOptions::default()
        },
    )
    .unwrap_or_else(|error| panic!("{profile}: {error}"))
}

/// Through a profile without a dpi, the face is laid out at the dpi the
/// canvas shows it at (decision 20 of the E4 stories): the default
/// profile's, else the first thermal profile's, else 300. The scene keeps
/// no dpi of its own, each item carries the dot of the dpi it was laid out
/// at, and a dpi given for the profile wins.
#[test]
fn a_profile_without_a_dpi_lays_the_face_out_at_the_canvas_s_dpi() {
    let pdf = json!({ "id": "o-pdf", "name": "PDF", "kind": "pdf", "colour": { "space": "srgb" } });
    let png = json!({
        "id": "o-png", "name": "PNG", "kind": "image", "colour": { "space": "srgb" }, "dpi": 300,
    });
    let mut label = read_value("label-thermal.json");
    label["outputs"].as_array_mut().unwrap().push(pdf.clone());
    // The default profile, the first, is thermal at 203 dpi: through the
    // PDF profile, the items of the thermal scene, on its dots.
    for (name, value, thermal) in [
        ("label-thermal", label.clone(), "o-m110"),
        ("sampler", sampler(), "o-thermal"),
    ] {
        let document = validated(value);
        let on_dots = scene(&document, thermal, None);
        let through_pdf = scene(&document, "o-pdf", None);
        assert_eq!(on_dots.dpi, Some(203), "{name}");
        assert_eq!(through_pdf.dpi, None, "{name}");
        assert!(!bitmap_texts(&on_dots).is_empty(), "{name}");
        assert_eq!(bitmap_texts(&through_pdf), bitmap_texts(&on_dots), "{name}");
        assert!(
            bitmap_texts(&through_pdf)
                .iter()
                .all(|(_, text)| text.dot == 125.123),
            "{name}"
        );
    }
    // A default profile without a dpi passes to the first thermal one, the
    // label printer's.
    let mut value = sampler();
    value["defaultOutput"] = json!("o-pdf");
    let document = validated(value);
    assert_eq!(
        bitmap_texts(&scene(&document, "o-pdf", None)),
        bitmap_texts(&scene(&document, "o-thermal", None))
    );
    // No default profile, the first an image profile at 300 dpi before the
    // thermal one at 203: the face at the first profile's 300.
    let mut value = sampler();
    let outputs = value["outputs"].as_array().unwrap().clone();
    value["outputs"] = json!([png.clone(), outputs[0], outputs[1]]);
    let document = validated(value);
    let through_pdf = scene(&document, "o-pdf", None);
    assert_eq!(through_pdf.dpi, None);
    assert_eq!(
        bitmap_texts(&through_pdf),
        bitmap_texts(&scene(&document, "o-png", None))
    );
    assert!(
        bitmap_texts(&through_pdf)
            .iter()
            .all(|(_, text)| text.dot == 84.667)
    );
    // A default profile at 300 dpi: the face at 300, as through that
    // profile, whatever the thermal one's dpi.
    let mut value = sampler();
    value["outputs"].as_array_mut().unwrap().push(png);
    value["defaultOutput"] = json!("o-png");
    let document = validated(value);
    let at_300 = scene(&document, "o-png", None);
    let through_pdf = scene(&document, "o-pdf", None);
    assert_eq!(through_pdf.dpi, None);
    assert_eq!(bitmap_texts(&through_pdf), bitmap_texts(&at_300));
    assert!(
        bitmap_texts(&through_pdf)
            .iter()
            .all(|(_, text)| text.dot == 84.667)
    );
    assert_ne!(
        bitmap_texts(&through_pdf),
        bitmap_texts(&scene(&document, "o-thermal", None))
    );
    // No profile with a dpi: 300, the dpi every output without one is drawn
    // at today; `label-thermal` with its PDF profile alone.
    let mut value = label;
    value["outputs"] = json!([pdf]);
    let document = validated(value);
    let alone = scene(&document, "o-pdf", None);
    assert_eq!(alone.dpi, None);
    assert!(!bitmap_texts(&alone).is_empty());
    assert!(
        bitmap_texts(&alone)
            .iter()
            .all(|(_, text)| text.dot == 84.667)
    );
    let given = scene(&document, "o-pdf", Some(300));
    assert_eq!(given.dpi, Some(300));
    assert_eq!(bitmap_texts(&alone), bitmap_texts(&given));
    // A dpi given for the profile wins, and is the scene's: the sampler
    // through its PDF profile at 300, not its thermal profile's 203.
    let document = validated(sampler());
    let given = scene(&document, "o-pdf", Some(300));
    assert_eq!(given.dpi, Some(300));
    assert!(
        bitmap_texts(&given)
            .iter()
            .all(|(_, text)| text.dot == 84.667)
    );
    assert_ne!(
        bitmap_texts(&given),
        bitmap_texts(&scene(&document, "o-pdf", None))
    );
}

/// A label in the bitmap face, exported through a `pdf` profile without a
/// dpi added beside its thermal profile, shows the cells of its thermal
/// print (decision 19 of the E4 stories, an acceptance criterion of story
/// E4-23): poppler's render of the PDF at the thermal profile's 203 dpi,
/// without anti-aliasing, gives the dots v5 prints for its frames in the
/// face, the other elements hidden as in [`bitmap_text_prints_v5_s_dots`].
/// A dot is printed where v5's grey is below the profile's threshold, 128,
/// and poppler's too.
#[cfg(feature = "pdf")]
#[test]
fn a_pdf_of_bitmap_text_shows_the_dots_of_its_thermal_print() {
    use mb_studio_render::backend::pdf::{PdfOptions, PdfSources, write_pdf};
    use pdf_support::{PdfTools, Tool};
    use scene_support::codes::against_v5::v5_page;
    use scene_support::text::against_v5::{blank, text_only};

    let test = "a_pdf_of_bitmap_text_shows_the_dots_of_its_thermal_print";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let pdf = json!({ "id": "o-pdf", "name": "PDF", "kind": "pdf", "colour": { "space": "srgb" } });
    let mut label = read_value("label-thermal.json");
    label["outputs"].as_array_mut().unwrap().push(pdf);
    for (name, value, thermal) in [
        ("label-thermal", label, "o-m110"),
        ("sampler", sampler(), "o-thermal"),
    ] {
        let document = text_only(&validated(value));
        let printed = v5_page(&document, "p1", thermal);
        let unprinted = v5_page(&blank(&document), "p1", thermal);
        assert!(
            unprinted.pixels.iter().all(|grey| *grey >= 128),
            "{name}: the page prints nothing without its text"
        );
        let through_pdf = scene(&document, "o-pdf", None);
        assert_eq!(through_pdf.dpi, None, "{name}");
        assert!(!bitmap_texts(&through_pdf).is_empty(), "{name}");
        let bytes = write_pdf(
            std::slice::from_ref(&through_pdf),
            &PdfSources::new(&document),
            &PdfOptions::default(),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .bytes;
        let path = folder.join(format!("{name}.pdf"));
        std::fs::write(&path, bytes).unwrap();
        // v5 prints the whole dots of the page, poppler a pixel more where
        // the page ends inside one: the sampler's 100 by 80 mm is 799.2 by
        // 639.4 dots. That pixel must stay blank.
        let render = tools.render_grey_aliased(&path, 1, 203);
        for (rendered, whole) in [
            (render.width, printed.width),
            (render.height, printed.height),
        ] {
            assert!(
                rendered == whole || rendered == whole + 1,
                "{name}: poppler's {rendered} pixels for v5's {whole} dots"
            );
        }
        let mut inked = 0;
        let mut differ = Vec::new();
        for y in 0..render.height {
            for x in 0..render.width {
                let dot = x < printed.width
                    && y < printed.height
                    && printed.pixels[(y * printed.width + x) as usize] < 128;
                inked += usize::from(dot);
                if dot != (render.at(x, y) < 128) {
                    differ.push((x, y));
                }
            }
        }
        assert!(inked > 0, "{name}");
        assert!(
            differ.is_empty(),
            "{name}: {} of v5's {inked} dots differ, first {:?} (PDF in {})",
            differ.len(),
            &differ[..differ.len().min(5)],
            folder.display()
        );
    }
}

/// The same on a long label: 300 mm at 600 dpi, the default profile's,
/// with text from 236 mm, 5,574 dots along, to near its end, where the
/// scene's dot, 42.333 µm, rounded from the dpi's pitch, would have
/// drifted by 0.04 of a dot, past the PDF's inset of 1/128. Poppler's render of the PDF at 600 dpi
/// without anti-aliasing lights exactly the dots the scene's rectangles
/// light.
#[cfg(feature = "pdf")]
#[test]
fn a_pdf_of_bitmap_text_far_along_a_long_label_keeps_to_its_dots() {
    use mb_studio_render::backend::pdf::{PdfOptions, PdfSources, write_pdf};
    use pdf_support::{PdfTools, Tool};

    let test = "a_pdf_of_bitmap_text_far_along_a_long_label_keeps_to_its_dots";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let document = validated(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "long-label",
        "title": "Long label",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": { "unit": "mm" },
        "pages": [{
            "id": "p1",
            "size": { "width": 300_000, "height": 20_000 },
            "elements": [
                {
                    "id": "near", "type": "text", "story": "s0",
                    "transform": at(2_000, 3_000, 60_000, 14_000),
                    "overflow": "clip", "verticalAlign": "top",
                },
                {
                    "id": "far", "type": "text", "story": "s1",
                    "transform": at(236_000, 3_000, 62_000, 14_000),
                    "overflow": "clip", "verticalAlign": "top",
                },
            ],
        }],
        "stories": [
            { "id": "s0", "defaults": { "font": "f-builtin", "size": 2_500 }, "text": "NEAR 0123\nnear" },
            {
                "id": "s1", "defaults": { "font": "f-builtin", "size": 2_500 },
                "text": "FAR 456789\nfar", "runs": [{ "text": "FAR 456789\n" }, { "text": "far", "underline": true }],
            },
        ],
        "fonts": [{
            "id": "f-builtin", "family": "Built-in 8x8", "weight": 400, "style": "normal",
            "source": { "builtin": "bitmap-8x8" },
        }],
        "defaultOutput": "o-png",
        "outputs": [
            { "id": "o-png", "name": "PNG", "kind": "image", "colour": { "space": "srgb" }, "dpi": 600 },
            { "id": "o-pdf", "name": "PDF", "kind": "pdf", "colour": { "space": "srgb" } },
        ],
    }));
    let through_pdf = scene(&document, "o-pdf", None);
    let texts = bitmap_texts(&through_pdf);
    assert_eq!(texts.len(), 2);
    assert!(texts.iter().all(|(_, text)| text.dot == 42.333));
    let bytes = write_pdf(
        std::slice::from_ref(&through_pdf),
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let path = pdf_support::scratch(test).join("long.pdf");
    std::fs::write(&path, bytes).unwrap();
    let render = tools.render_grey_aliased(&path, 1, 600);
    // 300 mm and 20 mm at 600 dpi: 7,086.6 and 472.4 dots.
    assert_eq!((render.width, render.height), (7_087, 473));
    let mut lit = vec![false; (render.width * render.height) as usize];
    for (_, text) in &texts {
        for rect in text.rectangles() {
            for y in rect.y..rect.y + rect.height {
                for x in rect.x..rect.x + rect.width {
                    lit[(y * i64::from(render.width) + x) as usize] = true;
                }
            }
        }
    }
    let far = lit
        .iter()
        .enumerate()
        .filter(|(at, lit)| **lit && *at as u32 % render.width > 5_500)
        .count();
    assert!(far > 1_000, "{far} dots of the far frame");
    let mut differ = Vec::new();
    for y in 0..render.height {
        for x in 0..render.width {
            if lit[(y * render.width + x) as usize] != (render.at(x, y) < 128) {
                differ.push((x, y));
            }
        }
    }
    assert!(
        differ.is_empty(),
        "{} dots differ, first {:?}",
        differ.len(),
        &differ[..differ.len().min(5)]
    );
}

/// `value` with an outline face, `f-outline`, the `leaflet-a5` label's
/// `f-sans`, and its resource.
fn with_outline(mut value: Value) -> Value {
    let label = read_value("leaflet-a5.json");
    let mut face = label["fonts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|font| font["id"] == "f-sans")
        .unwrap()
        .clone();
    let sha256 = face["source"]["resource"].clone();
    face["id"] = json!("f-outline");
    value["fonts"].as_array_mut().unwrap().push(face);
    value["resources"] = json!(
        label["resources"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|resource| resource["sha256"] == sha256)
            .cloned()
            .collect::<Vec<_>>()
    );
    value
}

/// The page's [`BitmapText`] items of the element at `index`, and its glyph
/// runs' texts, in the order its group draws them.
#[cfg(feature = "text-layout")]
fn drawn(scene: &PageScene, index: usize) -> (Vec<BitmapText>, Vec<String>) {
    use mb_studio_render::scene::Item;
    let mut texts = Vec::new();
    let mut runs = Vec::new();
    for item in &scene.items {
        let Item::Group(group) = item else { continue };
        if group.element != Some(index) {
            continue;
        }
        for item in &group.items {
            match item {
                Item::BitmapText(text) => texts.push(text.clone()),
                Item::GlyphRun(run) => runs.push(run.text.clone()),
                _ => {}
            }
        }
    }
    (texts, runs)
}

/// The cells and rules of `text` from its first cell's top left dot.
#[cfg(feature = "text-layout")]
fn relative(text: &BitmapText) -> (Vec<BitmapCell>, Vec<DotRect>) {
    let (x, y) = text.cells.first().map_or((0, 0), |cell| (cell.x, cell.y));
    (
        text.cells
            .iter()
            .map(|cell| BitmapCell {
                x: cell.x - x,
                y: cell.y - y,
                ..*cell
            })
            .collect(),
        text.rules
            .iter()
            .map(|rule| DotRect {
                x: rule.x - x,
                y: rule.y - y,
                ..*rule
            })
            .collect(),
    )
}

/// Story E4-51: a story that mixes the bitmap face with an outline face is
/// drawn, its outline runs as glyph runs and its runs in the bitmap face as
/// [`BitmapText`] items, at 203 and at 300 dpi. Each character in the face
/// is drawn with v5's cell for its run, wherever parley places it: the bits,
/// scale, slant, advance and underline in dots v5 prints for the run alone,
/// held to v5's dots here. Without `text-layout`, the frame is
/// `scene.text_pending`, as outline text is.
#[test]
fn a_story_that_mixes_faces_draws_v5_s_cells_for_its_bitmap_runs() {
    let bitmap = json!({
        "size": 4000, "italic": true, "underline": true, "letterSpacing": 200, "color": "#404040",
    });
    for dpi in [203, 300] {
        let mut mixed_run = bitmap.clone();
        mixed_run["text"] = json!("Bitmap mixed");
        mixed_run["font"] = json!("f-builtin");
        let frames = vec![
            (
                at(10000, 10000, 80000, 12000),
                "no-wrap",
                "middle",
                json!({ "font": "f-outline", "size": 3000 }),
                "AA Bitmap mixed end",
                json!([{ "text": "AA " }, mixed_run, { "text": " end" }]),
            ),
            (
                at(10000, 30000, 80000, 12000),
                "no-wrap",
                "middle",
                bitmap.clone(),
                "Bitmap mixed",
                Value::Null,
            ),
        ];
        let mut value = with_outline(document(&frames, &[]));
        value["outputs"][0]["dpi"] = json!(dpi);
        let document = validated(value);
        let (scene, pending) =
            build_page_partial_by_id(&document, "p1", "o-thermal", &SceneOptions::default())
                .unwrap();
        #[cfg(not(feature = "text-layout"))]
        {
            let codes: Vec<_> = pending.iter().map(|error| error.code).collect();
            assert_eq!(codes, [SceneErrorCode::TextPending]);
            assert!(codes[0].is_pending());
            let _ = scene;
        }
        #[cfg(feature = "text-layout")]
        {
            assert!(pending.is_empty(), "{pending:?}");
            // The run alone prints v5's dots.
            let mut alone = serde_json::to_value(&document).unwrap();
            alone["pages"][0]["elements"][0]["visible"] = json!(false);
            let alone = validated(alone);
            let (dots, _, inked) = differences(&alone, "p1", "o-thermal");
            assert!(inked > 0 && dots.is_empty(), "{dpi}: {dots:?}");
            let (texts, runs) = drawn(&scene, 0);
            assert_eq!(runs, ["AA ", " end"], "{dpi}");
            let [text] = texts.as_slice() else {
                panic!("{dpi}: {texts:?}");
            };
            let (v5, _) = drawn(&scene, 1);
            let [v5] = v5.as_slice() else {
                panic!("{dpi}: {v5:?}");
            };
            assert!((text.dot - 25_400.0 / f64::from(dpi)).abs() < 0.000_5);
            assert_eq!(
                (text.dot, text.scale, text.slant, &text.colour),
                (v5.dot, v5.scale, v5.slant, &v5.colour),
                "{dpi}"
            );
            assert_eq!(text.slant, 213);
            // 4 mm is 32 dots at 203 dpi and 47 at 300: a scale of 4 or 5.
            assert_eq!(text.scale, if dpi == 203 { 4 } else { 5 });
            assert_eq!(relative(text), relative(v5), "{dpi}");
            assert_eq!(text.cells.len(), "Bitmapmixed".len());
            let [rule] = text.rules.as_slice() else {
                panic!("{dpi}: {:?}", text.rules);
            };
            // Each cell 8 x scale dots plus 0.2 mm of letter spacing, which
            // is 2 dots at 203 dpi and at 300, across the 12 characters.
            let advance = 8 * i64::from(text.scale) + 2;
            assert_eq!(rule.width, 12 * advance, "{dpi}");
            assert_eq!(rule.height, i64::from(text.scale));
            // The rule from the baseline down, the cells standing on it.
            assert_eq!(rule.y, text.cells[0].y + 8 * i64::from(text.scale));
            // Clipped to the frame's box on dots.
            assert!(text.clip.is_some_and(|clip| clip.height.is_some()));
        }
    }
}

/// Story E4-51: in a frame that wraps, a run in the bitmap face longer than
/// the frame's width, between two outline runs, breaks only at its spaces:
/// each of its lines holds whole words of it, and its cells stand on whole
/// dots, one line's cells a line below the one before.
#[cfg(feature = "text-layout")]
#[test]
fn a_bitmap_run_between_outline_runs_breaks_only_at_its_spaces() {
    let words = "the bitmap run is longer than the frame is wide";
    let text = format!("Outline {words} outline");
    let frames = vec![(
        at(10000, 10000, 30000, 40000),
        "word-wrap",
        "top",
        json!({ "font": "f-outline", "size": 3000 }),
        text.as_str(),
        json!([
            { "text": "Outline " },
            { "text": words, "font": "f-builtin", "size": 3000 },
            { "text": " outline" },
        ]),
    )];
    let document = validated(with_outline(document(&frames, &[])));
    let scene = build_page_by_id(&document, "p1", "o-thermal", &SceneOptions::default()).unwrap();
    let (texts, runs) = drawn(&scene, 0);
    assert_eq!(runs.concat(), "Outline  outline");
    let cells: Vec<&BitmapCell> = texts.iter().flat_map(|text| &text.cells).collect();
    // 3 mm is 24 dots at 203 dpi, a scale of 3: one cell for each character
    // but the spaces, 39 of them.
    assert_eq!(cells.len(), words.replace(' ', "").len());
    let rows: Vec<i64> = {
        let mut rows: Vec<i64> = cells.iter().map(|cell| cell.y).collect();
        rows.dedup();
        rows
    };
    // The frame is 240 dots wide, ten cells of 24: the run takes lines.
    assert!(rows.len() >= 4, "{rows:?}");
    // Each line of cells, read back by their glyphs, is whole words of the
    // run, the gaps between them one cell for each space.
    let glyph = |rows: [u8; 8]| {
        (b'!'..=b'~')
            .map(char::from)
            .find(|character| {
                font8x8::UnicodeFonts::get(&font8x8::BASIC_FONTS, *character) == Some(rows)
            })
            .expect("an ASCII glyph")
    };
    let mut lines: Vec<String> = Vec::new();
    for row in &rows {
        let line: Vec<&&BitmapCell> = cells.iter().filter(|cell| cell.y == *row).collect();
        let mut out = String::new();
        for (index, cell) in line.iter().enumerate() {
            if index > 0 {
                let gap = (cell.x - line[index - 1].x) / 24 - 1;
                out.push_str(&" ".repeat(usize::try_from(gap).unwrap()));
            }
            out.push(glyph(cell.rows));
        }
        lines.push(out);
    }
    assert_eq!(lines.join(" "), words, "{lines:?}");
    for pair in rows.windows(2) {
        assert!(pair[1] > pair[0]);
    }
}

fn text(cells: Vec<BitmapCell>, slant: u16, clip: Option<DotClip>) -> BitmapText {
    BitmapText {
        dot: 125.123,
        scale: 2,
        colour: Colour::from_hex("#000000").unwrap(),
        slant,
        cells,
        rules: vec![DotRect {
            x: 0,
            y: 16,
            width: 40,
            height: 2,
        }],
        clip,
        alpha: 1000,
    }
}

/// [`BitmapText::rectangles`]: each row's touching bits one rectangle, or a
/// row of dots each with a slant, clipped.
#[test]
fn rectangles_are_the_lit_dots_clipped() {
    // An `L`: the left column of rows 0 to 6, then the whole bottom row.
    let mut rows = [0b0000_0001u8; 8];
    rows[7] = 0b1111_1111;
    let cell = BitmapCell { x: 10, y: 0, rows };
    let upright = text(vec![cell], 0, None).rectangles();
    assert_eq!(upright.len(), 9);
    assert_eq!(
        upright[0],
        DotRect {
            x: 10,
            y: 0,
            width: 2,
            height: 2
        }
    );
    assert_eq!(
        upright[7],
        DotRect {
            x: 10,
            y: 14,
            width: 16,
            height: 2
        }
    );
    // Slanted: a row of dots each, the top one 16 dots above the baseline
    // shifted by 16 x 213 / 1000, 3 dots.
    let slanted = text(vec![cell], 213, None).rectangles();
    assert_eq!(slanted.len(), 17);
    assert_eq!(
        slanted[0],
        DotRect {
            x: 13,
            y: 0,
            width: 2,
            height: 1
        }
    );
    // Clipped to dots 12 to 20 across and 4 to 15 down: the column and the
    // rule are cut away, the bottom row is cut to 8 dots and 1 row.
    let clip = DotClip {
        x: 12,
        y: 4,
        width: 8,
        height: Some(11),
    };
    assert_eq!(
        text(vec![cell], 0, Some(clip)).rectangles(),
        [DotRect {
            x: 12,
            y: 14,
            width: 8,
            height: 1
        }]
    );
    // A glyph far taller than its clip visits only the clip's rows.
    let huge = BitmapText {
        scale: 1_000_000,
        ..text(vec![cell], 213, Some(clip))
    };
    assert!(huge.rectangles().len() <= 11 * 8 + 1);
    // A cell beside its clip, however large, is passed over whole: none of
    // its 4,000,000,000 rows of dots, which the open clip would let through,
    // is visited.
    let beside = BitmapText {
        scale: 500_000_000,
        cells: vec![BitmapCell {
            x: -10_000_000_000,
            ..cell
        }],
        rules: Vec::new(),
        ..text(
            vec![cell],
            213,
            Some(DotClip {
                height: None,
                ..clip
            }),
        )
    };
    assert!(beside.rectangles().is_empty());
}

/// The page of [`document`] at 203 dpi is 799 by 639 dots, 510,561 dots: a
/// cell of 712 dots, a scale of 89, has fewer, and one of 720, a scale of
/// 90, more. A frame of `text` at `size` at `y`, its box the page's size.
fn large(size: i64, y: i64, overflow: &str, text: &str) -> StudioDocument {
    let frames = vec![(
        at(0, y, 100_000, 80_000),
        overflow,
        "top",
        json!({ "size": size, "italic": true }),
        text,
        Value::Null,
    )];
    validated(document(&frames, &[]))
}

/// v5 refuses a glyph that lights a dot and whose cell has more dots than
/// its canvas, the page, wherever it lies (`render.too_large`): the scene
/// refuses it as `scene.limit`, and draws a glyph with fewer as v5 prints
/// it.
#[test]
fn a_glyph_larger_than_the_page_is_refused_as_v5_refuses_it() {
    // 89,100 µm is 712 dots; 90,100 µm, 720.
    let drawn = large(89_100, 0, "no-wrap", "W");
    let (dots, scene, inked) = differences(&drawn, "p1", "o-thermal");
    assert!(inked > 0);
    assert!(dots.is_empty(), "{} dots differ", dots.len());
    assert!(
        bitmap_texts(&scene)
            .iter()
            .all(|(_, text)| text.scale == 89)
    );
    let options = ProjectOptions {
        thermal: true,
        ..ProjectOptions::default()
    };
    // On the page, and below it.
    for y in [0, 100_000] {
        let refused = large(90_100, y, "no-wrap", "W");
        let error =
            build_page_by_id(&refused, "p1", "o-thermal", &SceneOptions::default()).unwrap_err();
        assert_eq!(
            (error.code, error.element),
            (SceneErrorCode::Limit, Some(0))
        );
        assert_eq!(error.code.as_str(), "scene.limit");
        let projected = project_page(&refused, "p1", "o-thermal", &options).unwrap();
        let printed = render::render_gray_with_limits(
            &projected,
            render::options_for_document(&projected),
            &ProcessingLimits::default(),
        );
        assert!(matches!(printed, Err(RenderError::TooLarge)), "{y}");
    }
}

/// A text frame's cells that cannot show on the page are left out, as v5
/// draws nothing off its canvas: a story of 20,000 lines of slanted
/// 712-dot cells in an `auto-height` frame, all but its first below the
/// page, holds the items of its first line alone, which v5 prints alike,
/// and gives its rectangles as fast; a frame below the page holds none.
#[test]
fn only_the_cells_that_can_show_on_the_page_are_kept() {
    let long = large(89_100, 0, "auto-height", &"W ".repeat(20_000));
    let first = large(89_100, 0, "auto-height", "W");
    let items = |document: &StudioDocument| {
        let scene =
            build_page_by_id(document, "p1", "o-thermal", &SceneOptions::default()).unwrap();
        bitmap_texts(&scene)
            .into_iter()
            .map(|(_, text)| text.clone())
            .collect::<Vec<_>>()
    };
    let kept = items(&long);
    assert_eq!(kept, items(&first));
    assert_eq!(kept.iter().map(|text| text.cells.len()).sum::<usize>(), 1);
    assert!(!kept[0].rectangles().is_empty());
    let (dots, _, inked) = differences(&first, "p1", "o-thermal");
    assert!(inked > 0);
    assert!(dots.is_empty(), "{} dots differ", dots.len());
    assert!(items(&large(89_100, 100_000, "auto-height", "W")).is_empty());
}

/// A 254 dpi thermal page `page` micrometres wide and high, a dot being
/// 100 µm, holding one text frame `frame` (its box, and its turn as
/// `rotation`) of `text` with the story's `defaults`, which does not wrap.
fn on_dots(page: (i64, i64), frame: Value, defaults: Value, text: &str) -> StudioDocument {
    let mut value = document(
        &[(frame, "no-wrap", "top", defaults, text, Value::Null)],
        &[],
    );
    value["pages"][0]["size"] = json!({ "width": page.0, "height": page.1 });
    value["outputs"][0]["dpi"] = json!(254);
    validated(value)
}

/// The page v5 prints for `document`, a byte per dot.
fn v5_dots(document: &StudioDocument) -> Vec<u8> {
    let options = ProjectOptions {
        thermal: true,
        ..ProjectOptions::default()
    };
    let projected = project_page(document, "p1", "o-thermal", &options).unwrap();
    render::render_gray_with_limits(
        &projected,
        render::options_for_document(&projected),
        &ProcessingLimits::default(),
    )
    .unwrap()
    .pixels
}

/// The cells the scene keeps of the one line of [`on_dots`]'s frame, and
/// the check that the characters it leaves out are those v5 prints nothing
/// for: with each replaced by a space, v5 prints the same page, byte for
/// byte. With how many characters it leaves out.
fn kept_cells(
    page: (i64, i64),
    frame: &Value,
    defaults: &Value,
    text: &str,
) -> (Vec<BitmapCell>, usize) {
    let document = on_dots(page, frame.clone(), defaults.clone(), text);
    let scene = build_page_by_id(&document, "p1", "o-thermal", &SceneOptions::default()).unwrap();
    let mut kept = Vec::new();
    let mut cells = Vec::new();
    for (_, item) in bitmap_texts(&scene) {
        let clip = item.clip.unwrap();
        let cell = 8 * i64::from(item.scale);
        for drawn in &item.cells {
            // The line starts at the box's left edge, a cell per character.
            assert_eq!((drawn.x - clip.x) % cell, 0);
            kept.push(usize::try_from((drawn.x - clip.x) / cell).unwrap());
            cells.push(*drawn);
        }
    }
    let replaced: String = text
        .chars()
        .enumerate()
        .map(|(index, character)| {
            if kept.contains(&index) {
                character
            } else {
                ' '
            }
        })
        .collect();
    let left_out = text.chars().count() - kept.len();
    let full = v5_dots(&document);
    let less = v5_dots(&on_dots(page, frame.clone(), defaults.clone(), &replaced));
    assert!(full == less, "{frame}: a character left out prints in v5");
    (cells, left_out)
}

/// The cells the scene leaves out of a frame are those v5 prints nothing
/// for, and it keeps every cell that prints a dot on the page, at each edge:
/// an italic cell left of the page whose top rows slant onto it, a cell in
/// the page's last column and one in its last row, and in a turned frame
/// the cells off the page that its turn brings onto it. On a page of 300 by
/// 200 dots, in cells of 24 dots (an `M` lights its first column and its top
/// row).
#[test]
fn the_cells_left_out_print_nothing_and_those_kept_reach_the_page_s_edges() {
    let page = (30_000, 20_000);
    let upright = json!({ "size": 2400 });
    let italic = json!({ "size": 2400, "italic": true });
    let xs = |cells: &[BitmapCell]| cells.iter().map(|cell| cell.x).collect::<Vec<_>>();
    // Cells from 48 dots left of the page: the one at -24 lights dots 0
    // and 1 with its slant, the one at -48 none.
    let (cells, left_out) = kept_cells(page, &at(-4800, 5000, 12_000, 2400), &italic, "MMMMM");
    assert_eq!(xs(&cells), [-24, 0, 24, 48]);
    assert_eq!(left_out, 1);
    // Upright, the cell at -24 lights nothing on the page.
    let (cells, _) = kept_cells(page, &at(-4800, 5000, 12_000, 2400), &upright, "MMMMM");
    assert_eq!(xs(&cells), [0, 24, 48]);
    // A cell in the last column, 299, and one past the page.
    let (cells, left_out) = kept_cells(page, &at(27_500, 5000, 7200, 2400), &upright, "MMM");
    assert_eq!(xs(&cells), [275, 299]);
    assert_eq!(left_out, 1);
    // A cell in the last row, 199, and one below the page.
    let (cells, _) = kept_cells(page, &at(5000, 19_900, 7200, 2400), &upright, "MMM");
    assert_eq!(
        cells.iter().map(|cell| cell.y).collect::<Vec<_>>(),
        [199; 3]
    );
    let (cells, left_out) = kept_cells(page, &at(5000, 20_000, 7200, 2400), &upright, "MMM");
    assert!(cells.is_empty());
    assert_eq!(left_out, 3);
    // On a page of 200 by 300 dots, 20 cells from -140 to 316, turned a
    // quarter about the page's centre: the cells from -92 to 268 can turn
    // onto it, those off its sides too, and the 4 further out cannot.
    let mut turned = at(-14_000, 13_800, 48_000, 2400);
    turned["rotation"] = json!(90_000);
    let (cells, left_out) = kept_cells((20_000, 30_000), &turned, &upright, &"M".repeat(20));
    assert_eq!(xs(&cells), (-92..=268).step_by(24).collect::<Vec<_>>());
    assert_eq!(left_out, 4);
}

/// Frames at and across every edge and corner of the page, upright and
/// turned, leave out only characters that v5 prints nothing for.
#[test]
fn the_cells_left_out_print_nothing_in_v5() {
    let page = (30_000, 20_000);
    let text = "MWHT#@0QX".repeat(3);
    let mut left_out = 0;
    for rotation in [0, 90_000, 180_000, 15_000, 225_000] {
        for (x, y) in [
            (-60_000, 1000),
            (-30_000, 8000),
            (20_000, 1000),
            (25_000, 17_000),
            (-40_000, -1500),
            (5000, 19_000),
            (-50_000, 19_500),
            (10_000, -2000),
        ] {
            for defaults in [
                json!({ "size": 2400 }),
                json!({ "size": 3200, "italic": true, "underline": true }),
            ] {
                let mut frame = at(x, y, 90_000, 3400);
                frame["rotation"] = json!(rotation);
                left_out += kept_cells(page, &frame, &defaults, &text).1;
            }
        }
    }
    assert!(left_out > 100, "{left_out} characters left out");
}

/// A glyph whose cell has as many dots as the page is drawn, as v5 draws
/// it, and one with more refused: here 48 by 48 dots on a page of 96 by 24,
/// and of 95 by 24.
#[test]
fn a_glyph_as_large_as_the_page_is_drawn() {
    let drawn = on_dots(
        (9600, 2400),
        at(0, 0, 9600, 2400),
        json!({ "size": 4800 }),
        "M",
    );
    let (dots, scene, inked) = differences(&drawn, "p1", "o-thermal");
    assert!(inked > 0);
    assert!(dots.is_empty(), "{} dots differ", dots.len());
    assert!(bitmap_texts(&scene).iter().all(|(_, text)| text.scale == 6));
    let refused = on_dots(
        (9500, 2400),
        at(0, 0, 9500, 2400),
        json!({ "size": 4800 }),
        "M",
    );
    let error =
        build_page_by_id(&refused, "p1", "o-thermal", &SceneOptions::default()).unwrap_err();
    assert_eq!(error.code, SceneErrorCode::Limit);
}

/// v5 refuses only a glyph that lights a dot: a space larger than the page,
/// underlined, is drawn, its rule as v5 draws it. Here two cells of 200
/// dots on a page of 50 by 300.
#[test]
fn a_space_larger_than_the_page_is_drawn() {
    let document = on_dots(
        (5000, 30_000),
        at(0, 0, 40_000, 30_000),
        json!({ "size": 20_000, "underline": true }),
        "  ",
    );
    let (dots, scene, inked) = differences(&document, "p1", "o-thermal");
    assert!(inked > 0);
    assert!(dots.is_empty(), "{} dots differ", dots.len());
    let texts = bitmap_texts(&scene);
    assert!(
        texts
            .iter()
            .all(|(_, text)| text.cells.is_empty() && text.scale == 25)
    );
    assert!(texts.iter().any(|(_, text)| !text.rules.is_empty()));
}
