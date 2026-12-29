// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-51 in the layout and the scene: a story that mixes the built-in
//! bitmap face with an outline face, laid out by `layout_frame` at 203 dpi
//! and drawn by the scene. Where its lines break, the characters its glyph
//! runs and pieces hold, the direction of its text in the bitmap face
//! beside right-to-left text, and how a line ends in that face.
//!
//! The outline faces are subsets of DejaVu Sans in `fixtures/layout/fonts/`
//! (that folder's README): `dejavu-sans-400.ttf`, and
//! `dejavu-sans-no-space.ttf`, which has neither a space nor a word joiner,
//! nor a left-to-right mark. The crate archive, which cannot build
//! `text-layout`, leaves this file and the fixtures out.

use base64::Engine as _;
use mb_studio_render::layout::{
    ClusterFlags, FontSources, FrameContext, FrameLayout, TextEngine, TextFrame, layout_frame,
};
use mb_studio_render::model::{Container, DocumentLimits, Element, StudioDocument, validate_value};
use mb_studio_render::scene::{BitmapText, Item, SceneErrorCode, SceneOptions, build_page_by_id};
use mb_studio_render::store::sha256_hex;
use serde_json::{Value, json};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout/fonts");

/// The bitmap face, `bm`; DejaVu Sans Book, `dv`; and the same without a
/// space, a word joiner or a left-to-right mark, `ns`. Each outline face
/// with its resource, its bytes in the document.
fn faces() -> (Vec<Value>, Vec<Value>) {
    let mut fonts = vec![json!({
        "id": "bm", "family": "Built-in 8x8", "weight": 400, "style": "normal",
        "source": { "builtin": "bitmap-8x8" },
    })];
    let mut resources = Vec::new();
    for (id, file) in [
        ("dv", "dejavu-sans-400.ttf"),
        ("ns", "dejavu-sans-no-space.ttf"),
    ] {
        let bytes = std::fs::read(format!("{FONTS}/{file}")).expect("a face");
        let sha256 = sha256_hex(&bytes);
        resources.push(json!({
            "sha256": sha256, "name": file, "mediaType": "font/ttf",
            "byteLength": bytes.len(),
            "dataBase64": base64::engine::general_purpose::STANDARD.encode(&bytes),
        }));
        fonts.push(json!({
            "id": id, "family": id, "weight": 400, "style": "normal",
            "source": { "resource": sha256 },
        }));
    }
    (fonts, resources)
}

/// A 203 dpi thermal page holding one text frame, `width` micrometres wide
/// and 40 mm tall, top-aligned, that `overflow`s, its story `text` in `dv`
/// at 3 mm unless `defaults` say otherwise, with `runs` when not `null`.
fn document(
    width: i64,
    overflow: &str,
    defaults: Value,
    text: &str,
    runs: Value,
) -> StudioDocument {
    aligned(width, "top", overflow, defaults, text, runs)
}

/// [`document`], its frame aligned `vertical`ly.
fn aligned(
    width: i64,
    vertical: &str,
    overflow: &str,
    defaults: Value,
    text: &str,
    runs: Value,
) -> StudioDocument {
    framed(
        (100_000, 80_000),
        (10_000, 10_000, width),
        vertical,
        overflow,
        defaults,
        text,
        runs,
    )
}

/// [`aligned`], on a page of `page` micrometres, the frame at `x` and `y`,
/// `width` wide, of `at`.
fn framed(
    page: (i64, i64),
    at: (i64, i64, i64),
    vertical: &str,
    overflow: &str,
    defaults: Value,
    text: &str,
    runs: Value,
) -> StudioDocument {
    let (fonts, resources) = faces();
    let (x, y, width) = at;
    let mut merged = json!({ "font": "dv", "size": 3000 });
    for (key, value) in defaults.as_object().expect("defaults") {
        merged[key] = value.clone();
    }
    let mut story = json!({ "id": "s0", "defaults": merged, "text": text });
    if !runs.is_null() {
        story["runs"] = runs;
    }
    let value = json!({
        "format": "makersbrain.studio", "version": 6, "id": "mixed", "title": "Mixed",
        "createdAt": "2026-12-29T10:00:00Z", "modifiedAt": "2026-12-29T10:00:00Z",
        "display": { "unit": "mm" },
        "pages": [{
            "id": "p1", "size": { "width": page.0, "height": page.1 },
            "elements": [{
                "id": "t0", "type": "text", "story": "s0", "overflow": overflow,
                "verticalAlign": vertical,
                "transform": { "x": x, "y": y, "width": width, "height": 40000 },
            }],
        }],
        "stories": [story], "fonts": fonts, "resources": resources,
        "outputs": [{
            "id": "o-thermal", "name": "Thermal", "kind": "thermal",
            "colour": { "space": "mono" }, "dpi": 203,
            "raster": { "dither": "threshold", "threshold": 128 },
            "printer": { "model": "m110" },
        }],
    });
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// The frame of `document` laid out at 203 dpi.
fn lay(document: &StudioDocument) -> FrameLayout {
    lay_in(&mut TextEngine::new(), document)
}

/// [`lay`], by `engine`.
fn lay_in(engine: &mut TextEngine, document: &StudioDocument) -> FrameLayout {
    let element = &document.pages[0].elements[0];
    let Element::Text { .. } = element else {
        panic!("a text frame");
    };
    layout_frame(
        &TextFrame::of(element).expect("a frame"),
        &document.stories[0],
        &document.fonts,
        &mut FrameContext {
            engine,
            sources: FontSources {
                store: None,
                resources: &document.resources,
            },
            scale: None,
            dpi: Some(203),
        },
    )
    .expect("the frame lays out")
}

/// Each line's text.
fn lines(laid: &FrameLayout, text: &str) -> Vec<String> {
    laid.story
        .lines()
        .map(|(paragraph, line)| text[line.text.offset_by(paragraph.start).bytes()].to_owned())
        .collect()
}

/// The texts of the glyph runs the scene draws for the frame of `document`.
fn glyph_runs(document: &StudioDocument) -> Vec<String> {
    let scene = build_page_by_id(document, "p1", "o-thermal", &SceneOptions::default())
        .expect("the page builds");
    let mut runs = Vec::new();
    for item in &scene.items {
        let Item::Group(group) = item else { continue };
        for item in &group.items {
            if let Item::GlyphRun(run) = item {
                runs.push(run.text.clone());
            }
        }
    }
    runs
}

/// The text of each of the frame's pieces, line by line, and whether the
/// piece is in the bitmap face.
fn pieces(laid: &FrameLayout, text: &str) -> Vec<Vec<(String, bool)>> {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    laid.metrics()
        .lines
        .iter()
        .map(|line| {
            line.pieces
                .iter()
                .map(|piece| {
                    let range = piece.text.start.utf16 as usize..piece.text.end.utf16 as usize;
                    (
                        String::from_utf16(&utf16[range]).expect("UTF-16"),
                        piece.bitmap.is_some(),
                    )
                })
                .collect()
        })
        .collect()
}

/// The outline characters of `laid`, in visual order, each with how many
/// glyphs its cluster holds and its flags.
fn outline_clusters(laid: &FrameLayout, text: &str) -> Vec<(String, usize, ClusterFlags)> {
    let mut out = Vec::new();
    for paragraph in &laid.story.paragraphs {
        let layout = &paragraph.layout;
        for cluster in &layout.clusters {
            if layout.spans[cluster.span as usize].face.as_ref() == "bitmap-8x8" {
                continue;
            }
            out.push((
                text[cluster.text.offset_by(paragraph.start).bytes()].to_owned(),
                cluster.glyphs.len(),
                cluster.flags,
            ));
        }
    }
    out
}

/// The review of story E4-51: an outline character beside text in the
/// bitmap face keeps its glyph in a face that has neither a word joiner nor
/// a space. The layout keeps the two together with a word joiner, which
/// such a face shapes into the character after it, as a ligature that the
/// joiner's cluster starts: the character's cluster takes its glyphs. In
/// the glyph runs, the pieces and the clusters, every outline character is
/// drawn, as it is in a face with a space (`dv`).
#[test]
fn an_outline_character_beside_bitmap_text_keeps_its_glyph_in_a_face_without_a_joiner() {
    let cases = [
        (
            "cupAA",
            json!([{ "text": "cup", "font": "bm" }, { "text": "AA" }]),
            "AA",
        ),
        (
            "AAcupAA",
            json!([{ "text": "AA" }, { "text": "cup", "font": "bm" }, { "text": "AA" }]),
            "AAAA",
        ),
        (
            "EUR12,50",
            json!([{ "text": "EUR", "font": "bm" }, { "text": "12,50" }]),
            "12,50",
        ),
        (
            "12,50EUR",
            json!([{ "text": "12,50" }, { "text": "EUR", "font": "bm" }]),
            "12,50",
        ),
    ];
    for face in ["ns", "dv"] {
        for (text, runs, outline) in &cases {
            let document = document(
                60_000,
                "word-wrap",
                json!({ "font": face }),
                text,
                runs.clone(),
            );
            let laid = lay(&document);
            assert_eq!(lines(&laid, text), [*text], "{face} {text}");
            assert_eq!(glyph_runs(&document).concat(), *outline, "{face} {text}");
            let outline_pieces: String = pieces(&laid, text)[0]
                .iter()
                .filter(|(_, bitmap)| !bitmap)
                .map(|(text, _)| text.as_str())
                .collect();
            assert_eq!(outline_pieces, *outline, "{face} {text}");
            let clusters = outline_clusters(&laid, text);
            assert_eq!(
                clusters
                    .iter()
                    .map(|(text, ..)| text.as_str())
                    .collect::<String>(),
                *outline,
                "{face} {text}"
            );
            for (character, glyphs, flags) in &clusters {
                assert_eq!(*glyphs, 1, "{face} {text}: {character}");
                assert!(
                    !flags.contains(ClusterFlags::LIGATURE_CONTINUATION)
                        && !flags.contains(ClusterFlags::MISSING),
                    "{face} {text}: {character} {flags:?}"
                );
            }
        }
    }
}

/// Each line's clusters' texts, in visual order, and whether their x run
/// left to right, each cluster starting where the one before ends.
fn visual(laid: &FrameLayout, text: &str) -> Vec<String> {
    laid.story
        .lines()
        .map(|(paragraph, line)| {
            let clusters = &paragraph.layout.clusters
                [line.clusters.start as usize..line.clusters.end as usize];
            for pair in clusters.windows(2) {
                let end = pair[0].x + pair[0].advance;
                assert!(
                    (end - pair[1].x).abs() < 0.05,
                    "{text}: {end} {}",
                    pair[1].x
                );
            }
            clusters
                .iter()
                .map(|cluster| &text[cluster.text.offset_by(paragraph.start).bytes()])
                .collect()
        })
        .collect()
}

/// The review of story E4-51: text in the bitmap face beside right-to-left
/// text reads left to right, in its order, and the paragraph takes the
/// direction its own text gives it, its text in the face included: each
/// line holds its characters in the order the same text all in an outline
/// face holds them, its clusters tiling it.
#[test]
fn bitmap_text_beside_right_to_left_text_reads_left_to_right() {
    let cases = [
        (
            "שלום abc def עולם",
            json!([{ "text": "שלום " }, { "text": "abc def", "font": "bm" }, { "text": " עולם" }]),
        ),
        (
            "abc שלום",
            json!([{ "text": "abc ", "font": "bm" }, { "text": "שלום" }]),
        ),
        (
            "שלוםabcעולם",
            json!([{ "text": "שלום" }, { "text": "abc", "font": "bm" }, { "text": "עולם" }]),
        ),
        (
            "abcשלום def",
            json!([{ "text": "abc", "font": "bm" }, { "text": "שלום " }, { "text": "def", "font": "bm" }]),
        ),
    ];
    for (text, runs) in cases {
        let mixed = lay(&document(80_000, "word-wrap", json!({}), text, runs));
        let outline = lay(&document(80_000, "word-wrap", json!({}), text, Value::Null));
        assert_eq!(visual(&mixed, text), visual(&outline, text), "{text}");
    }
    // Set right to left, the line's cells in the face still follow one
    // another left to right: `abc def` is seven cells of 24 dots.
    let text = "שלום abc def עולם";
    let laid = lay(&document(
        80_000,
        "word-wrap",
        json!({}),
        text,
        json!([{ "text": "שלום " }, { "text": "abc def", "font": "bm" }, { "text": " עולם" }]),
    ));
    let metrics = laid.metrics();
    let cells: Vec<i64> = metrics.lines[0]
        .pieces
        .iter()
        .filter_map(|piece| piece.bitmap.as_ref())
        .map(|bitmap| bitmap.x)
        .collect();
    let [x] = cells[..] else {
        panic!("{cells:?}");
    };
    let piece = metrics.lines[0]
        .pieces
        .iter()
        .find(|piece| piece.bitmap.is_some())
        .expect("a piece in the face");
    assert_eq!(piece.bitmap.as_ref().unwrap().cells.len(), 7);
    assert!(x > 0);
}

/// The review of story E4-51: in a paragraph with right-to-left text, whose
/// stretches of boxes stand between marks, a line breaks beside text in the
/// bitmap face only where its text breaks, at its spaces, as without the
/// marks: never between `abc,`, `cup` in the face and `;def`, nor inside a
/// word, and inside a stretch in the face at its spaces. The one limit, as
/// `mixed.rs` records it: a left-to-right mark of the text's own has an
/// opportunity before it, where the text has none.
#[test]
fn beside_right_to_left_text_a_line_breaks_only_where_its_text_breaks() {
    let cases = [
        (
            25_000,
            "שלום abc,cup;def ghi",
            json!([{ "text": "שלום abc," }, { "text": "cup", "font": "bm" }, { "text": ";def ghi" }]),
            vec!["שלום ", "abc,cup;def ", "ghi"],
        ),
        (
            25_000,
            "abc,cup;def שלום ghi",
            json!([{ "text": "abc," }, { "text": "cup", "font": "bm" }, { "text": ";def שלום ghi" }]),
            vec!["abc,cup;def ", "שלום ghi"],
        ),
        (
            25_000,
            "שלום abc cup tea mug def ghi",
            json!([
                { "text": "שלום abc " },
                { "text": "cup tea mug", "font": "bm" },
                { "text": " def ghi" },
            ]),
            vec!["שלום abc ", "cup tea ", "mug def ghi"],
        ),
    ];
    for (width, text, runs, expected) in cases {
        let laid = lay(&document(width, "word-wrap", json!({}), text, runs));
        let lines = lines(&laid, text);
        assert_eq!(lines, expected, "{text}");
        for line in &lines[..lines.len() - 1] {
            assert!(line.ends_with(' '), "{text}: {lines:?}");
        }
    }
    // The limit: `abcdef\u{200E}ghijkl` breaks before its mark, where the
    // same text all in the outline face breaks at its spaces.
    let text = "שלום abcdef\u{200E}ghijkl cup";
    let laid = lay(&document(
        20_000,
        "word-wrap",
        json!({}),
        text,
        json!([{ "text": "שלום abcdef\u{200E}ghijkl " }, { "text": "cup", "font": "bm" }]),
    ));
    assert_eq!(lines(&laid, text), ["שלום abcdef", "\u{200E}ghijkl cup"]);
    let outline = lay(&document(20_000, "word-wrap", json!({}), text, Value::Null));
    assert_eq!(
        lines(&outline, text),
        ["שלום ", "abcdef\u{200E}ghijkl ", "cup"]
    );
}

/// The scene's glyph runs of the frame of `document`, each with its first
/// glyph's y, and its bitmap texts.
fn drawn(document: &StudioDocument) -> (Vec<(String, f64)>, Vec<BitmapText>) {
    let scene = build_page_by_id(document, "p1", "o-thermal", &SceneOptions::default())
        .expect("the page builds");
    let mut runs = Vec::new();
    let mut texts = Vec::new();
    for item in &scene.items {
        let Item::Group(group) = item else { continue };
        for item in &group.items {
            match item {
                Item::GlyphRun(run) => runs.push((run.text.clone(), run.glyphs[0].y)),
                Item::BitmapText(text) => texts.push(text.clone()),
                _ => {}
            }
        }
    }
    (runs, texts)
}

/// The review of story E4-51: where the paragraph's text has no break
/// opportunity between text in the bitmap face and the outline text beside
/// it, the line does not break there, though parley gives every box one on
/// both sides: the word joiner between them keeps them on one line, which
/// the scene draws, the cells on the baseline of the outline text beside
/// them, a line below the first.
#[test]
fn a_line_breaks_beside_bitmap_text_only_where_its_text_breaks() {
    let cases = [
        (
            20_000,
            "Total EUR12,50",
            json!([{ "text": "Total " }, { "text": "EUR", "font": "bm" }, { "text": "12,50" }]),
            ["Total ", "EUR12,50"],
            "12,50",
        ),
        (
            25_000,
            "one two Mug,cup;tea",
            json!([{ "text": "one two Mug," }, { "text": "cup", "font": "bm" }, { "text": ";tea" }]),
            ["one two ", "Mug,cup;tea"],
            "Mug,",
        ),
    ];
    for (width, text, runs, expected, beside) in cases {
        let document = document(width, "word-wrap", json!({}), text, runs);
        let laid = lay(&document);
        assert_eq!(lines(&laid, text), expected, "{text}");
        let (runs, texts) = drawn(&document);
        let [cells] = texts.as_slice() else {
            panic!("{text}: {texts:?}");
        };
        let first = cells.cells[0];
        let baseline = (first.y + 8 * i64::from(cells.scale)) as f64 * cells.dot;
        let y = |name: &str| {
            runs.iter()
                .find(|(run, _)| run == name)
                .unwrap_or_else(|| panic!("{text}: {runs:?}"))
                .1
        };
        assert!(
            (baseline - y(beside)).abs() <= cells.dot,
            "{text}: {baseline} {runs:?}"
        );
        assert!(runs[0].1 < y(beside) - 1000.0, "{text}: {runs:?}");
    }
}

/// The review of story E4-51: in a frame that wraps, a word in the bitmap
/// face wider than the frame starts a line of its own and breaks where the
/// line is full, as many whole cells to a line as fit, as v5 breaks a word
/// longer than a line (`bitmap::wrap`); its trailing space stays on its
/// last line. A frame that does not wrap keeps it whole on one line.
#[test]
fn a_bitmap_word_wider_than_the_frame_breaks_between_its_cells() {
    // 3 mm is 24 dots at 203 dpi, a cell 3.003 mm wide: 20 mm, 159.8 dots,
    // holds six; `xx ` and five would fit the first line.
    let text = "xx abcdefghijklmn yy";
    let runs = json!([
        { "text": "xx " },
        { "text": "abcdefghijklmn ", "font": "bm" },
        { "text": "yy" },
    ]);
    let laid = lay(&document(
        20_000,
        "word-wrap",
        json!({}),
        text,
        runs.clone(),
    ));
    assert_eq!(lines(&laid, text), ["xx ", "abcdef", "ghijkl", "mn yy"]);
    // Each of the word's lines starts at the content box's left edge.
    let metrics = laid.metrics();
    for line in &metrics.lines[1..] {
        let bitmap = line.pieces[0].bitmap.as_ref().expect("cells");
        assert_eq!(bitmap.x, 0);
    }
    // v5's breaker gives the same lines to the text all in the face, which
    // leave out the white space they break at.
    let all = lay(&document(
        20_000,
        "word-wrap",
        json!({ "font": "bm" }),
        text,
        Value::Null,
    ));
    let trimmed: Vec<String> = lines(&laid, text)
        .iter()
        .map(|line| line.trim_end().to_owned())
        .collect();
    assert_eq!(lines(&all, text), trimmed);
    let laid = lay(&document(20_000, "no-wrap", json!({}), text, runs));
    assert_eq!(lines(&laid, text), [text]);
}

/// The right edge of the last cell of the line `line`, in micrometres from
/// the content box's left edge.
fn last_cell_end(laid: &FrameLayout, line: usize, text: &str) -> f32 {
    let (paragraph, line) = laid.story.lines().nth(line).expect("a line");
    paragraph.layout.clusters[line.clusters.start as usize..line.clusters.end as usize]
        .iter()
        .filter(|cluster| {
            let character = &text[cluster.text.offset_by(paragraph.start).bytes()];
            !character.trim().is_empty()
        })
        .map(|cluster| cluster.x + cluster.advance)
        .fold(f32::MIN, f32::max)
}

/// The review of story E4-51: the white space that ends a line's last box
/// hangs past the line, as an outline line's does: a line set right ends
/// at its last character, one centred is centred without the white space,
/// a justified one reaches the frame's right edge by widening its outline
/// spaces, and the line's width leaves the white space out; a line set
/// left does not move.
#[test]
fn white_space_ending_a_line_s_last_box_hangs() {
    // `CUP ` is four cells of 24 dots at 203 dpi, 12.01 mm; the first line,
    // `aa bb CUP `, wraps before `dddddd` in 30 mm.
    let text = "aa bb CUP dddddd";
    let runs = json!([
        { "text": "aa bb " },
        { "text": "CUP ", "font": "bm" },
        { "text": "dddddd" },
    ]);
    let dot = 25_400.0 / 203.0;
    let space = 24.0 * dot;
    let laid = |align: &str| {
        lay(&document(
            30_000,
            "word-wrap",
            json!({ "align": align }),
            text,
            runs.clone(),
        ))
    };
    let left = laid("left");
    assert_eq!(lines(&left, text), ["aa bb CUP ", "dddddd"]);
    let width = |laid: &FrameLayout| laid.story.lines().next().expect("a line").1.width;
    // The width ends where parley ends the box, its cells on the nearest
    // dot.
    let left_end = last_cell_end(&left, 0, text);
    assert!(
        (width(&left) - left_end).abs() <= dot / 2.0,
        "{} {left_end}",
        width(&left)
    );
    let right = laid("right");
    let end = last_cell_end(&right, 0, text);
    assert!((end - 30_000.0).abs() <= dot / 2.0, "{end}");
    assert!((width(&right) - width(&left)).abs() < 0.05);
    let centre = laid("center");
    let end = last_cell_end(&centre, 0, text);
    let start = centre.story.lines().next().unwrap().1.x;
    assert!(
        ((start + end) / 2.0 - 15_000.0).abs() <= dot,
        "{start} {end}"
    );
    let justified = laid("justify");
    let end = last_cell_end(&justified, 0, text);
    assert!((end - 30_000.0).abs() <= dot / 2.0, "{end}");
    let line = justified.story.lines().next().unwrap().1;
    assert!((line.width - 30_000.0).abs() <= dot / 2.0, "{}", line.width);
    // Its two outline spaces share the white space's width, above what
    // parley gives them to reach the box's own right edge.
    assert!(line.word_spacing > space / 2.0, "{}", line.word_spacing);
    // The last line, which is not justified, does not move.
    let last = justified.story.lines().nth(1).unwrap().1;
    assert_eq!(last.x, 0.0);
}

/// The review of story E4-51: a frame laid out again from the engine's
/// cache gives the layout it gave first, each line with a cell in the face
/// on whole dots, without reading the paragraphs again; the same story set
/// lower in its frame moves its lines to the dots there, and back.
#[test]
fn a_frame_laid_out_again_from_the_cache_gives_the_same_layout() {
    let text = "Speckled mug\nCone 6 glaze, 350 ml";
    let runs = json!([
        { "text": "Speckled " },
        { "text": "mug\nCone", "font": "bm" },
        { "text": " 6 glaze, " },
        { "text": "350", "font": "bm", "size": 4000 },
        { "text": " ml" },
    ]);
    let top = aligned(40_000, "top", "word-wrap", json!({}), text, runs.clone());
    let bottom = aligned(40_000, "bottom", "word-wrap", json!({}), text, runs);
    // What the frame laid out, but for how many paragraphs it laid out.
    let laid_in = |engine: &mut TextEngine, document: &StudioDocument| {
        let mut laid = lay_in(engine, document);
        laid.story.layouts = 0;
        laid
    };
    let mut engine = TextEngine::new();
    let first = laid_in(&mut engine, &top);
    let laid = engine.counters().layouts;
    assert_eq!(laid_in(&mut engine, &top), first);
    assert_eq!(
        laid_in(&mut engine, &bottom),
        laid_in(&mut TextEngine::new(), &bottom)
    );
    assert_eq!(laid_in(&mut engine, &top), first);
    assert_eq!(engine.counters().layouts, laid);
    // Each line with a cell in the face sits on whole dots, at either place.
    for frame in [&top, &bottom] {
        let laid = lay_in(&mut engine, frame);
        let metrics = laid.metrics();
        let mut placed = 0;
        for ((paragraph, line), measured) in laid.story.lines().zip(&metrics.lines) {
            if measured.pieces.iter().any(|piece| piece.bitmap.is_some()) {
                let dots = f64::from(laid.top + paragraph.top + line.baseline) * 203.0 / 25_400.0;
                assert!((dots - dots.round()).abs() < 0.001, "{dots}");
                placed += 1;
            }
        }
        assert_eq!(placed, 2);
    }
    engine.clear_cache();
    assert_eq!(laid_in(&mut engine, &top), first);
}

/// The review of story E4-51: the scene draws the cells of a frame that
/// mixes the bitmap face with an outline face that show on the page, a cell
/// that lies on its dots, even in part, and no other; it refuses a cell with
/// more dots than the page, which a cell as large as the page has not, and
/// a run of blank cells larger than the page is drawn. At 203 dpi a size of
/// 3 mm is cells of 24 dots, on a page of 100 by 80 mm, 800 by 640 dots; a
/// frame 40 mm wide at `x` has its left edge on the dot of the centre of
/// its 320 dots, less 160.
#[test]
fn a_mixed_frame_draws_the_cells_on_the_page_and_refuses_one_larger_than_it() {
    let runs = |style: Value| {
        let mut bitmap = json!({ "text": "BB", "font": "bm" });
        for (key, value) in style.as_object().expect("a style") {
            bitmap[key] = value.clone();
        }
        json!([bitmap, { "text": " ab" }])
    };
    let cells = |x: i64, y: i64, style: Value| -> Vec<i64> {
        let document = framed(
            (100_000, 80_000),
            (x, y, 40_000),
            "top",
            "word-wrap",
            json!({}),
            "BB ab",
            runs(style),
        );
        drawn(&document)
            .1
            .iter()
            .flat_map(|text| text.cells.iter().map(|cell| cell.x))
            .collect()
    };
    // The page's last dot is 799: a cell there shows, one at 800 does not.
    assert_eq!(cells(99_974, 10_000, json!({})), [799]);
    assert_eq!(cells(100_099, 10_000, json!({})), Vec::<i64>::new());
    // A cell from -24 to 0 does not show; one from -23 does. Set italic, it
    // reaches 24 x 213 / 1000, 5 dots, farther right: from -24, it shows.
    assert_eq!(cells(-6006, 10_000, json!({})), Vec::<i64>::new());
    assert_eq!(cells(-5881, 10_000, json!({})), [-23]);
    assert_eq!(cells(-6006, 10_000, json!({ "italic": true })), [-24]);
    // Below the page, or above it, nothing.
    assert_eq!(cells(10_000, 81_000, json!({})), Vec::<i64>::new());
    assert_eq!(cells(10_000, -45_000, json!({})), Vec::<i64>::new());
    assert_eq!(cells(10_000, 10_000, json!({})).len(), 2);

    // On a page of 5 by 5 mm, 40 by 40 dots, a cell of 80 dots is refused,
    // and one of 40 dots, at 5.005 mm, is not; a run of blank cells of 80
    // dots, spaces, is drawn.
    let small = |size: u64, text: &str| {
        framed(
            (5005, 5005),
            (0, 0, 40_000),
            "top",
            "word-wrap",
            json!({}),
            &format!("ab{text}"),
            json!([{ "text": "ab" }, { "text": text, "font": "bm", "size": size }]),
        )
    };
    let error = build_page_by_id(
        &small(10_000, "M"),
        "p1",
        "o-thermal",
        &SceneOptions::default(),
    )
    .unwrap_err();
    assert_eq!(error.code, SceneErrorCode::Limit);
    for document in [small(5005, "M"), small(10_000, "   ")] {
        build_page_by_id(&document, "p1", "o-thermal", &SceneOptions::default())
            .expect("the page builds");
    }
}

/// The review of story E4-51: shrink-to-fit scales a bitmap run's size with
/// the outline runs', then rounds it to dots, as E4-11 rounds a size: here
/// 6 mm, cells of 48 dots at 203 dpi, scale 6, shrunk to about two thirds,
/// cells of 31 dots, scale 3.
#[test]
fn a_shrunk_mixed_frame_scales_its_cells_with_its_outline_text() {
    let text = "Mug CUP";
    let runs = json!([{ "text": "Mug " }, { "text": "CUP", "font": "bm", "size": 6000 }]);
    let scales = |width: i64| {
        let laid = lay(&document(
            width,
            "shrink-to-fit",
            json!({}),
            text,
            runs.clone(),
        ));
        let scales: Vec<u32> = laid
            .metrics()
            .lines
            .iter()
            .flat_map(|line| line.pieces.iter())
            .filter_map(|piece| piece.bitmap.as_ref().map(|bitmap| bitmap.scale))
            .collect();
        (laid.scale, scales)
    };
    let (scale, unshrunk) = scales(60_000);
    assert_eq!(scale, Some(1000));
    assert!(unshrunk.iter().all(|scale| *scale == 6), "{unshrunk:?}");
    let (scale, shrunk) = scales(14_000);
    let permille = scale.expect("shrink-to-fit");
    assert!((500..700).contains(&permille), "{permille}");
    #[allow(clippy::cast_possible_truncation)]
    let dots =
        (f64::from(6000.0f32 * (f32::from(permille) / 1000.0)) * 203.0 / 25_400.0).round() as u32;
    assert!(!shrunk.is_empty());
    assert!(
        shrunk.iter().all(|scale| *scale == dots.max(8) / 8),
        "{shrunk:?}"
    );
    assert!(shrunk.iter().all(|scale| *scale == 3), "{shrunk:?}");
}

/// The review of story E4-51: in a story that mixes the faces, a line with
/// a cell in the face, the bitmap text alone on it or not, sits on whole
/// dots, in any paragraph, wherever the frame's vertical alignment places
/// the story; a line all in the outline face stays where it was laid out,
/// its baseline in its paragraph that of the same text all in the outline
/// face.
#[test]
fn only_a_line_with_a_cell_in_the_face_moves_onto_dots() {
    let text = "Speckled mug\nCUP 350\nCone glaze";
    let runs = json!([
        { "text": "Speckled mug\n" },
        { "text": "CUP 350", "font": "bm" },
        { "text": "\nCone glaze" },
    ]);
    for vertical in ["top", "middle", "bottom"] {
        let mixed = lay(&aligned(
            40_000,
            vertical,
            "word-wrap",
            json!({}),
            text,
            runs.clone(),
        ));
        let outline = lay(&aligned(
            40_000,
            vertical,
            "word-wrap",
            json!({}),
            text,
            Value::Null,
        ));
        let lines: Vec<_> = mixed.story.lines().collect();
        let plain: Vec<_> = outline.story.lines().collect();
        assert_eq!((lines.len(), plain.len()), (3, 3), "{vertical}");
        // The second paragraph, the bitmap text alone, on whole dots.
        let (paragraph, line) = lines[1];
        assert!(paragraph.top > 0.0);
        let dots = f64::from(mixed.top + paragraph.top + line.baseline) * 203.0 / 25_400.0;
        assert!((dots - dots.round()).abs() < 0.001, "{vertical}: {dots}");
        // The first and third, all in the outline face, unmoved.
        for index in [0, 2] {
            assert_eq!(
                lines[index].1.baseline, plain[index].1.baseline,
                "{vertical}"
            );
        }
    }
}
