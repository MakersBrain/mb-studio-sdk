// SPDX-License-Identifier: AGPL-3.0-or-later
//! `measureText` (story E4-14), natively: `mb_studio_wasm::measure_text_json`.
//!
//! - Each of the 20 text frames of E4-10's frame fixture
//!   (`crates/mb-studio-render/fixtures/layout/frames/document.json`) gives
//!   the `TextMetrics` that `layouts.json` holds for it, and its pieces
//!   tile each line.
//! - Each text frame of the converted goldens
//!   (`tools/convert-v5/fixtures/expected`) gives what `layout_frame` gives
//!   the frame of the document natively, the story filled with the
//!   document's preview record, or `layout.bitmap_pending` for a story in
//!   the bitmap face until story E4-11.
//! - A character that the run's face lacks is a `missing` piece of its
//!   own; a line that wraps at a soft hyphen gives the hyphen of its face on
//!   the piece that ends there; a justified line gives its word spacing.
//! - A record fills the story as `materialize` fills it, derived columns
//!   included, and the result holds the story laid out.
//! - The request's checks: the errors of `fixtures/engine-errors.json` are
//!   tested in `tests/engine_errors.rs`; this file tests where the request's
//!   parts are found and the scale.
//! - `fixtures/engine-text.json` holds what `measureText` returns natively
//!   for the 20 frames and for the cases above, with the faces to put first,
//!   for the Node and Chromium runs to compare with the module's, and for
//!   mb-studio's inline host (story E4-15). Run with `UPDATE_ENGINE_TEXT=1`
//!   to rewrite it after a change that is meant to change it.
//!
//! Each test thread has its own store and text engine.
#![cfg(feature = "studio")]

use mb_studio_render::layout::{FontSources, FrameContext, TextEngine, TextFrame, layout_frame};
use mb_studio_render::model::{Container, DocumentLimits, Element, StudioDocument, validate};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use mb_studio_render::template::{self, Options};
use mb_studio_wasm::{ErrorCode, StudioError, measure_text_json};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const FRAMES: &str = "crates/mb-studio-render/fixtures/layout/frames";
const FONTS: &str = "crates/mb-studio-render/fixtures/layout/fonts";
const CORPUS: &str = "tools/convert-v5/fixtures/expected";
const FILE: &str = "fixtures/engine-text.json";
const UPDATE: &str = "UPDATE_ENGINE_TEXT";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = workspace().join(path);
    fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn json_file(path: &str) -> Value {
    serde_json::from_slice(&read(path)).unwrap()
}

/// Puts the face in `file` of the layout fixtures into this thread's store,
/// and returns the font `id` with its bytes as its resource.
fn put_face(id: &str, file: &str) -> Value {
    let bytes = read(&format!("{FONTS}/{file}"));
    let sha256 = sha256_hex(&bytes);
    mb_studio_wasm::put_resource(&sha256, "font/ttf", bytes).unwrap();
    json!({
        "id": id, "family": "DejaVu Sans", "weight": 400, "style": "normal",
        "source": { "resource": sha256 },
    })
}

fn measure(request: &Value) -> Value {
    let result = measure_text_json(&request.to_string())
        .unwrap_or_else(|error| panic!("{}: {}", error.code().as_str(), error.text()));
    serde_json::from_str(&result).unwrap()
}

fn refusal(request: &Value) -> StudioError {
    measure_text_json(&request.to_string()).expect_err("the request is refused")
}

fn field(error: &StudioError) -> Option<&str> {
    error.details().field.as_deref()
}

/// The fonts a story names, its defaults' first, each once, from `fonts`.
fn named_fonts(story: &Value, fonts: &[Value]) -> Vec<Value> {
    let mut ids = vec![story["defaults"]["font"].as_str().unwrap()];
    for run in story["runs"].as_array().into_iter().flatten() {
        if let Some(id) = run["font"].as_str()
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids.iter()
        .map(|id| fonts.iter().find(|font| font["id"] == *id).unwrap().clone())
        .collect()
}

/// The request of the text frame `frame` of `document`, on a page of
/// `elements`.
fn frame_request(document: &Value, elements: &[Value], frame: &Value) -> Value {
    let story = document["stories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|story| story["id"] == frame["story"])
        .unwrap();
    let fonts = named_fonts(story, document["fonts"].as_array().unwrap());
    let mut request = json!({ "frame": frame, "story": story, "fonts": fonts });
    if fonts
        .iter()
        .any(|font| font["source"].get("builtin").is_some())
    {
        request["dpi"] = document["outputs"][0]["dpi"].clone();
    }
    if let Some(path) = frame.get("path") {
        request["path"] = elements
            .iter()
            .find(|element| element["id"] == path["element"])
            .unwrap()
            .clone();
    }
    request
}

/// A length of the result or a fixture, as the layout's `f32`.
fn length(value: &Value) -> f32 {
    value
        .as_f64()
        .unwrap_or_else(|| panic!("not a length: {value}")) as f32
}

/// `metrics` without its lines' pieces, with every length as an `f32`, so
/// that the result and a fixture compare whatever digits each writes.
fn comparable(metrics: &Value) -> Value {
    let lines: Vec<Value> = metrics["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            json!({
                "start": line["start"], "end": line["end"],
                "baseline": length(&line["baseline"]), "width": length(&line["width"]),
            })
        })
        .collect();
    let mut out = json!({
        "lines": lines,
        "height": length(&metrics["height"]),
        "overflows": metrics["overflows"],
    });
    if let Some(scale) = metrics.get("scale") {
        out["scale"] = scale.clone();
    }
    out
}

/// The pieces of each line cover its text, in order and without a gap, and
/// lie left to right, each starting where the one before it ends; each has
/// the line's word spacing, and only the last can carry a hyphen.
fn check_pieces(at: &str, metrics: &Value) {
    for (index, line) in metrics["lines"].as_array().unwrap().iter().enumerate() {
        let pieces = line["pieces"].as_array().unwrap();
        assert!(!pieces.is_empty(), "{at}: line {index} has no piece");
        let mut start = line["start"].as_u64().unwrap();
        let mut x: Option<f32> = None;
        for (number, piece) in pieces.iter().enumerate() {
            assert_eq!(piece["start"].as_u64(), Some(start), "{at}: line {index}");
            start = piece["end"].as_u64().unwrap();
            if let Some(x) = x {
                assert!(
                    (length(&piece["x"]) - x).abs() < 0.01,
                    "{at}: line {index} piece {number} starts at {} not {x}",
                    piece["x"]
                );
            }
            x = Some(length(&piece["x"]) + length(&piece["width"]));
            assert!(piece["wordSpacing"].is_number(), "{at}");
            assert_eq!(
                piece["wordSpacing"], pieces[0]["wordSpacing"],
                "{at}: line {index}"
            );
            if number + 1 < pieces.len() {
                assert!(piece.get("hyphen").is_none(), "{at}: line {index}");
            }
            assert!(
                piece.get("missing").is_none_or(|missing| missing == true),
                "{at}"
            );
        }
        assert_eq!(line["end"].as_u64(), Some(start), "{at}: line {index}");
    }
}

/// Acceptance: every frame of E4-10's frame fixture gives, through the
/// request, the `TextMetrics` that `layouts.json` records for it.
#[test]
fn every_fixture_frame_gives_its_recorded_lines() {
    let document = json_file(&format!("{FRAMES}/document.json"));
    for (font, file) in [
        ("f400", "dejavu-sans-400.ttf"),
        ("f700", "dejavu-sans-700.ttf"),
    ] {
        let put = put_face(font, file);
        assert_eq!(
            document["fonts"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["id"] == font)
                .unwrap()["source"],
            put["source"]
        );
    }
    let recorded: Vec<Value> = String::from_utf8(read(&format!("{FRAMES}/layouts.json")))
        .unwrap()
        .trim_matches(|c| c == '[' || c == ']' || c == '\n')
        .split(",\n")
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let frames = document["pages"][0]["elements"].as_array().unwrap();
    assert_eq!(frames.len(), 20);
    assert_eq!(recorded.len(), frames.len());
    for (frame, record) in frames.iter().zip(&recorded) {
        let id = frame["id"].as_str().unwrap();
        assert_eq!(record["frame"], id);
        let metrics = measure(&frame_request(&document, frames, frame));
        let expected = &record["metrics"];
        let mut wanted = json!({
            "lines": expected["lines"].as_array().unwrap().iter().map(|line| json!({
                "start": line["start"], "end": line["end"],
                "baseline": length(&line["baseline"]), "width": length(&line["width"]),
            })).collect::<Vec<_>>(),
            "height": length(&expected["height"]),
            "overflows": expected["overflows"],
        });
        if let Some(scale) = expected.get("scale") {
            wanted["scale"] = scale.clone();
        }
        assert_eq!(comparable(&metrics), wanted, "{id}");
        assert!(metrics.get("story").is_none(), "{id}");
        check_pieces(id, &metrics);
        // Each kept line's pieces start at its x in the fixture.
        for (line, laid) in metrics["lines"]
            .as_array()
            .unwrap()
            .iter()
            .zip(record["lines"].as_array().unwrap())
        {
            assert_eq!(length(&line["pieces"][0]["x"]), length(&laid["x"]), "{id}");
        }
    }
}

/// The document of a converted golden, validated, and its JSON.
fn golden(path: &str) -> (StudioDocument, Value) {
    let bytes = read(path);
    let document = validate(&bytes, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{path}: {errors:?}"));
    (document, serde_json::from_slice(&bytes).unwrap())
}

/// Acceptance: each text frame of the converted goldens gives through the
/// request what `layout_frame` gives the frame in its document, filled with
/// the document's preview record, or `layout.bitmap_pending` at the bitmap
/// face's source for a story in it, until story E4-11.
#[test]
fn every_golden_text_frame_gives_the_native_lines() {
    let mut frames = 0;
    let mut outline = 0;
    // The frames refused in the bitmap face and for an unreadable font.
    let mut refused_by = [0; 2];
    let mut entries: Vec<_> = fs::read_dir(workspace().join(CORPUS))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".mbs.json"))
        .collect();
    entries.sort();
    for name in entries {
        let path = format!("{CORPUS}/{name}");
        let (document, value) = golden(&path);
        let mut store = ResourceStore::new();
        for resource in value["resources"].as_array().into_iter().flatten() {
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(resource["dataBase64"].as_str().unwrap())
                .unwrap();
            let sha256 = resource["sha256"].as_str().unwrap();
            let media = resource["mediaType"].as_str().unwrap();
            mb_studio_wasm::put_resource(sha256, media, bytes.clone()).unwrap();
            store.put(sha256, media, bytes).unwrap();
        }
        // The preview record, as the canvas shows it.
        let record: Option<BTreeMap<String, String>> =
            value["data"].get("records").map(|records| {
                let index = value["data"]["previewRecord"].as_u64().unwrap_or(0) as usize;
                serde_json::from_value(records[index].clone()).unwrap()
            });
        let filled = match &record {
            Some(record) => {
                template::materialize(&document, record, Options::default())
                    .unwrap_or_else(|error| panic!("{name}: {error}"))
                    .document
            }
            None => document.clone(),
        };
        let mut engine = TextEngine::new();
        for (p, page) in value["pages"].as_array().unwrap().iter().enumerate() {
            for (e, element) in page["elements"].as_array().unwrap().iter().enumerate() {
                if element["type"] != "text" {
                    continue;
                }
                frames += 1;
                let at = format!("{name} page {p} element {e}");
                let elements = page["elements"].as_array().unwrap();
                let mut request = frame_request(&value, elements, element);
                if let Some(record) = &record {
                    request["record"] = json!(record);
                    if let Some(derived) = value["data"].get("derived") {
                        request["derived"] = derived.clone();
                    }
                }
                let laid_element = &filled.pages[p].elements[e];
                let Element::Text { story: id, .. } = laid_element else {
                    panic!("{at}: not a text frame");
                };
                let story = filled
                    .stories
                    .iter()
                    .find(|story| story.id.as_str() == id.as_str())
                    .unwrap();
                let native = layout_frame(
                    &TextFrame::of(laid_element).unwrap(),
                    story,
                    &filled.fonts,
                    &mut FrameContext {
                        engine: &mut engine,
                        sources: FontSources {
                            store: Some(&store),
                            resources: &[],
                        },
                        scale: None,
                    },
                );
                match native {
                    Ok(laid) => {
                        outline += 1;
                        let metrics = measure(&request);
                        let lines: Vec<Value> = laid
                            .metrics()
                            .lines
                            .iter()
                            .map(|line| {
                                json!({
                                    "start": line.text.start.utf16, "end": line.text.end.utf16,
                                    "baseline": line.baseline, "width": line.width,
                                })
                            })
                            .collect();
                        let mut wanted = json!({
                            "lines": lines, "height": laid.height, "overflows": laid.overflows,
                        });
                        if let Some(scale) = laid.scale {
                            wanted["scale"] = json!(scale);
                        }
                        assert_eq!(comparable(&metrics), wanted, "{at}");
                        check_pieces(&at, &metrics);
                        if record.is_some() {
                            assert_eq!(
                                metrics["story"],
                                serde_json::to_value(story).unwrap(),
                                "{at}"
                            );
                        }
                    }
                    Err(error) => {
                        // The same refusal, at the source of the same font.
                        let refused = refusal(&request);
                        assert_eq!(refused.code().as_str(), error.code.as_str(), "{at}");
                        let source = match refused.code() {
                            ErrorCode::LayoutBitmapPending => "builtin",
                            ErrorCode::LayoutFontUnreadable => "resource",
                            other => panic!("{at}: {}", other.as_str()),
                        };
                        let field = field(&refused).unwrap();
                        let index: usize = field
                            .strip_prefix("/fonts/")
                            .and_then(|rest| rest.strip_suffix(&format!("/source/{source}")))
                            .unwrap_or_else(|| panic!("{at}: {field}"))
                            .parse()
                            .unwrap();
                        let font = &filled.fonts[error.font.unwrap()];
                        assert_eq!(request["fonts"][index]["id"], font.id.as_str(), "{at}");
                        refused_by[usize::from(source == "resource")] += 1;
                    }
                }
            }
        }
    }
    eprintln!("{frames} text frames: {outline} laid out, {refused_by:?} refused");
    assert!(frames > 30, "{frames} text frames");
}

fn frame_value(overflow: &str, width: u64, height: u64) -> Value {
    json!({
        "id": "frame-e2-36-marker", "type": "text", "story": "story",
        "transform": { "x": 0, "y": 0, "width": width, "height": height },
        "overflow": overflow,
    })
}

fn story_value(text: &str, defaults: Value, runs: Value) -> Value {
    let mut merged = json!({ "font": "f400", "size": 4000 });
    for (key, value) in defaults.as_object().unwrap() {
        merged[key] = value.clone();
    }
    let mut story = json!({ "id": "story", "defaults": merged, "text": text });
    if !runs.is_null() {
        story["runs"] = runs;
    }
    story
}

/// Acceptance: a character that no font of its run has is a piece of its
/// own, marked `missing`; the characters around it are not.
#[test]
fn a_character_the_face_lacks_is_a_missing_piece() {
    let font = put_face("f400", "dejavu-sans-no-hyphens.ttf");
    // The face has `a` to `z` and the space, and no Greek.
    let text = "mug \u{3b1}\u{3b2} cup";
    let request = json!({
        "frame": frame_value("no-wrap", 80_000, 10_000),
        "story": story_value(text, json!({}), Value::Null),
        "fonts": [font],
    });
    let metrics = measure(&request);
    check_pieces("missing", &metrics);
    let pieces = metrics["lines"][0]["pieces"].as_array().unwrap();
    let ranges: Vec<(u64, u64, bool)> = pieces
        .iter()
        .map(|piece| {
            (
                piece["start"].as_u64().unwrap(),
                piece["end"].as_u64().unwrap(),
                piece.get("missing") == Some(&json!(true)),
            )
        })
        .collect();
    assert_eq!(ranges, [(0, 4, false), (4, 6, true), (6, 10, false)]);
    assert!(pieces.iter().all(|piece| piece.get("run").is_none()));
    // In runs, a missing run of characters is still its own piece, with
    // its run's index.
    let runs = json!([{ "text": "mug \u{3b1}" }, { "text": "\u{3b2} cup", "size": 5000 }]);
    let request = json!({
        "frame": frame_value("no-wrap", 80_000, 10_000),
        "story": story_value(text, json!({}), runs),
        "fonts": [font],
    });
    let metrics = measure(&request);
    let pieces: Vec<(u64, u64, u64, bool)> = metrics["lines"][0]["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|piece| {
            (
                piece["start"].as_u64().unwrap(),
                piece["end"].as_u64().unwrap(),
                piece["run"].as_u64().unwrap(),
                piece.get("missing").is_some(),
            )
        })
        .collect();
    assert_eq!(
        pieces,
        [
            (0, 4, 0, false),
            (4, 5, 0, true),
            (5, 6, 1, true),
            (6, 10, 1, false)
        ]
    );
}

/// A line that wraps at a soft hyphen ends with the hyphen its face has, on
/// the piece that ends at the soft hyphen: U+2010, else U+002D, else
/// nothing.
#[test]
fn a_soft_hyphen_break_gives_the_face_hyphen() {
    for (file, hyphen) in [
        ("dejavu-sans-400.ttf", "\u{2010}"),
        ("dejavu-sans-no-u2010.ttf", "-"),
        ("dejavu-sans-no-hyphens.ttf", ""),
    ] {
        let font = put_face("f400", file);
        let text = "pottery wheel\u{ad}thrown mugs";
        let request = json!({
            "frame": frame_value("word-wrap", 32_000, 30_000),
            "story": story_value(text, json!({}), Value::Null),
            "fonts": [font],
        });
        let metrics = measure(&request);
        check_pieces(file, &metrics);
        let lines = metrics["lines"].as_array().unwrap();
        let first = &lines[0];
        // "pottery wheel\u{ad}": the soft hyphen ends the first line.
        assert_eq!(first["end"], 14, "{file}: {metrics}");
        let last = first["pieces"].as_array().unwrap().last().unwrap();
        assert_eq!(last["end"], 14, "{file}");
        assert_eq!(last["hyphen"], hyphen, "{file}");
        for line in &lines[1..] {
            for piece in line["pieces"].as_array().unwrap() {
                assert!(piece.get("hyphen").is_none(), "{file}");
            }
        }
    }
}

/// A justified line's pieces carry its word spacing; its paragraph's last
/// line and an unjustified line have none.
#[test]
fn a_justified_line_gives_its_word_spacing() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let text = "Speckled stoneware mug, wheel thrown and fired to cone 6 with a matte white glaze.";
    for (align, justified) in [("justify", true), ("left", false)] {
        let request = json!({
            "frame": frame_value("word-wrap", 60_000, 60_000),
            "story": story_value(text, json!({ "align": align }), Value::Null),
            "fonts": [font],
        });
        let metrics = measure(&request);
        check_pieces(align, &metrics);
        let lines = metrics["lines"].as_array().unwrap();
        assert!(lines.len() > 2, "{align}");
        for (index, line) in lines.iter().enumerate() {
            let spacing = length(&line["pieces"][0]["wordSpacing"]);
            if justified && index + 1 < lines.len() {
                assert!(spacing > 0.0, "{align}: line {index}");
                assert_eq!(length(&line["width"]), 60_000.0, "{align}: line {index}");
            } else {
                assert_eq!(spacing, 0.0, "{align}: line {index}");
            }
        }
    }
}

/// A record fills the story's text and runs as `materialize` fills them,
/// after the derived columns, in order, in the request's locale and on its
/// date; the result holds the story laid out, whose text the offsets count.
#[test]
fn a_record_fills_the_story_with_its_derived_columns() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let text = "{{name}} {{price}}\n{{@date}}";
    let runs = json!([
        { "text": "{{name}} " },
        { "text": "{{price}}\n{{@date}}", "size": 3000 },
    ]);
    let request = json!({
        "frame": frame_value("auto-height", 80_000, 10_000),
        "story": story_value(text, json!({}), runs),
        "fonts": [font],
        "record": { "name": "Mug", "amount": "1234.5" },
        "derived": [
            { "name": "number", "expression": "{{amount | number:2}}" },
            { "name": "price", "expression": "{{number}} EUR" },
        ],
        "locale": "fr",
        "currentDate": "2026-12-29",
    });
    let metrics = measure(&request);
    let story = &metrics["story"];
    let filled = story["text"].as_str().unwrap();
    assert!(filled.starts_with("Mug "), "{filled}");
    assert!(filled.ends_with(" EUR\n2026-12-29"), "{filled}");
    assert!(!filled.contains("{{"), "{filled}");
    assert_eq!(story["runs"].as_array().unwrap().len(), 2, "{story}");
    let lines = metrics["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    let utf16 = |text: &str| text.encode_utf16().count() as u64;
    let first_paragraph = filled.split('\n').next().unwrap();
    assert_eq!(lines[0]["end"].as_u64(), Some(utf16(first_paragraph)));
    assert_eq!(lines[1]["end"].as_u64(), Some(utf16(filled)));
    check_pieces("record", &metrics);
    // The same story laid out as written, without a record: no `story`.
    let mut bare = request.clone();
    for key in ["record", "derived", "locale", "currentDate"] {
        bare.as_object_mut().unwrap().remove(key);
    }
    let metrics = measure(&bare);
    assert!(metrics.get("story").is_none());
    assert_eq!(metrics["lines"][1]["end"].as_u64(), Some(utf16(text)));
}

/// Where the request's errors point, beyond the cases of
/// `fixtures/engine-errors.json`.
#[test]
fn errors_point_into_the_request() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let base = json!({
        "frame": frame_value("word-wrap", 40_000, 20_000),
        "story": story_value("Mug", json!({}), Value::Null),
        "fonts": [font],
    });
    let with = |pointer: &str, value: Value| {
        let mut request = base.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        request.pointer_mut(parent).unwrap()[key] = value;
        request
    };
    let cases = [
        (with("/frame/overflow", json!("wrap")), "/frame/overflow"),
        (
            with("/story/defaults/size", json!(0)),
            "/story/defaults/size",
        ),
        (with("/fonts/0/weight", json!("bold")), "/fonts/0/weight"),
        (
            with("/story/runs", json!([{ "text": "Mu" }])),
            "/story/runs",
        ),
        (
            with("/story/defaults/font", json!("f700")),
            "/story/defaults/font",
        ),
        (
            with("/fonts", json!([font.clone(), font.clone()])),
            "/fonts/1/id",
        ),
    ];
    for (request, pointer) in cases {
        let error = refusal(&request);
        assert_eq!(error.code(), ErrorCode::DocumentInvalid, "{pointer}");
        assert_eq!(field(&error), Some(pointer));
    }
    let mut on_path = base.clone();
    on_path["frame"]["path"] = json!({ "element": "curve" });
    let error = refusal(&on_path);
    assert_eq!(field(&error), Some("/frame/path/element"));
    on_path["path"] = json!({
        "id": "curve", "type": "path",
        "transform": { "x": 0, "y": 0, "width": 10_000, "height": 10_000 },
        "commands": [{ "kind": "M", "values": [0, 1] }, { "kind": "L", "values": [1, 1] }],
    });
    measure(&on_path);
}

/// A fixed scale lays a shrink-to-fit frame out in one layout at that
/// scale, out of range outside 1 to 1000; every other frame ignores it.
#[test]
fn a_fixed_scale_shrinks_only_a_shrink_to_fit_frame() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let story = story_value("Speckled stoneware mug", json!({}), Value::Null);
    let shrink = json!({
        "frame": frame_value("shrink-to-fit", 20_000, 10_000),
        "story": story, "fonts": [font],
    });
    let searched = measure(&shrink);
    let found = searched["scale"].as_u64().unwrap();
    assert!(found < 1000, "{searched}");
    let mut fixed = shrink.clone();
    fixed["scale"] = json!(found);
    assert_eq!(comparable(&measure(&fixed)), comparable(&searched));
    fixed["scale"] = json!(500);
    assert_eq!(measure(&fixed)["scale"], 500);
    for scale in [json!(0), json!(1001), json!(-3), json!(70_000)] {
        fixed["scale"] = scale.clone();
        let error = refusal(&fixed);
        assert_eq!(error.code(), ErrorCode::LayoutOutOfRange, "{scale}");
        assert_eq!(field(&error), Some("/scale"));
    }
    fixed["scale"] = json!(2.5);
    assert_eq!(refusal(&fixed).code(), ErrorCode::RequestInvalidJson);
    let mut wrap = shrink.clone();
    wrap["frame"]["overflow"] = json!("word-wrap");
    let plain = measure(&wrap);
    wrap["scale"] = json!(0);
    assert_eq!(measure(&wrap), plain);
    assert!(plain.get("scale").is_none());
}

/// The faces of `fixtures/engine-text.json`, by the id its requests give
/// each, with their files.
const FACES: [(&str, &str); 4] = [
    ("f400", "dejavu-sans-400.ttf"),
    ("f700", "dejavu-sans-700.ttf"),
    ("no-u2010", "dejavu-sans-no-u2010.ttf"),
    ("no-hyphens", "dejavu-sans-no-hyphens.ttf"),
];

const DESCRIPTION: &str = "What measureText (story E4-14) returns natively, for the Node and \
Chromium runs of @makersbrain/studio-sdk to compare with the module's and for mb-studio's inline \
host (story E4-15). puts are putResource's argument triples, {\"$file\": path} the bytes of the \
file at the path from the repository's root: the DejaVu Sans subsets of \
crates/mb-studio-render/fixtures/layout/fonts, which the harnesses put into the module's store \
first. In calls, each request, the JSON of TextFrameRequest, with the result that \
measureText returns for it natively, parsed: the 20 text frames of \
crates/mb-studio-render/fixtures/layout/frames/document.json under their ids, whose lines are \
the metrics of layouts.json there, then a character the face lacks, a soft hyphen in faces with \
U+2010, with U+002D alone and with neither, a justified paragraph, a story filled with a record \
and its derived columns, and a shrink-to-fit frame at a fixed scale. A result's lengths are the \
layout's f32 micrometres, each written as the shortest decimal that reads back as it. \
crates/mb-studio-wasm/tests/measure_text.rs writes this file with UPDATE_ENGINE_TEXT=1.";

/// The calls of `fixtures/engine-text.json`: a name and a request.
fn text_calls(fonts: &BTreeMap<&str, Value>) -> Vec<(String, Value)> {
    let mut calls = Vec::new();
    let document = json_file(&format!("{FRAMES}/document.json"));
    let frames = document["pages"][0]["elements"].as_array().unwrap();
    for frame in frames {
        calls.push((
            frame["id"].as_str().unwrap().to_owned(),
            frame_request(&document, frames, frame),
        ));
    }
    let face = |id: &str| {
        let mut font = fonts[id].clone();
        font["id"] = json!("f400");
        font
    };
    calls.push((
        "a Greek pair the face lacks".to_owned(),
        json!({
            "frame": frame_value("no-wrap", 80_000, 10_000),
            "story": story_value("mug \u{3b1}\u{3b2} cup", json!({}), Value::Null),
            "fonts": [face("no-hyphens")],
        }),
    ));
    for (name, id) in [
        ("a soft hyphen in a face with U+2010", "f400"),
        ("a soft hyphen in a face with U+002D alone", "no-u2010"),
        ("a soft hyphen in a face with neither", "no-hyphens"),
    ] {
        calls.push((
            name.to_owned(),
            json!({
                "frame": frame_value("word-wrap", 32_000, 30_000),
                "story": story_value("pottery wheel\u{ad}thrown mugs", json!({}), Value::Null),
                "fonts": [face(id)],
            }),
        ));
    }
    calls.push((
        "a justified paragraph".to_owned(),
        json!({
            "frame": frame_value("word-wrap", 60_000, 60_000),
            "story": story_value(
                "Speckled stoneware mug, wheel thrown and fired to cone 6 with a matte white glaze.",
                json!({ "align": "justify" }),
                Value::Null,
            ),
            "fonts": [face("f400")],
        }),
    ));
    calls.push((
        "a story filled with a record and its derived columns".to_owned(),
        json!({
            "frame": frame_value("auto-height", 80_000, 10_000),
            "story": story_value(
                "{{name}} {{price}}\n{{@date}}",
                json!({}),
                json!([
                    { "text": "{{name}} " },
                    { "text": "{{price}}\n{{@date}}", "size": 3000 },
                ]),
            ),
            "fonts": [face("f400")],
            "record": { "name": "Mug", "amount": "1234.5" },
            "derived": [
                { "name": "number", "expression": "{{amount | number:2}}" },
                { "name": "price", "expression": "{{number}} EUR" },
            ],
            "locale": "fr",
            "currentDate": "2026-12-29",
        }),
    ));
    calls.push((
        "a shrink-to-fit frame at a fixed scale".to_owned(),
        json!({
            "frame": frame_value("shrink-to-fit", 20_000, 10_000),
            "story": story_value("Speckled stoneware mug", json!({}), Value::Null),
            "fonts": [face("f400")],
            "scale": 600,
        }),
    ));
    calls
}

/// `fixtures/engine-text.json` holds what `measureText` returns natively for
/// each of its calls, after its puts.
#[test]
fn the_text_fixture_holds_the_native_results() {
    let mut puts = Vec::new();
    let mut fonts = BTreeMap::new();
    for (id, file) in FACES {
        let path = format!("{FONTS}/{file}");
        let font = put_face(id, file);
        puts.push(json!([font["source"]["resource"], "font/ttf", { "$file": path }]));
        fonts.insert(id, font);
    }
    /// The file's members in the order the description gives them.
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct File {
        spdx_license: &'static str,
        description: &'static str,
        puts: Vec<Value>,
        calls: Vec<Call>,
    }
    #[derive(serde::Serialize)]
    struct Call {
        name: String,
        request: Value,
        result: Value,
    }
    let calls = text_calls(&fonts)
        .into_iter()
        .map(|(name, request)| {
            let result = measure(&request);
            Call {
                name,
                request,
                result,
            }
        })
        .collect();
    let file = File {
        spdx_license: "AGPL-3.0-or-later",
        description: DESCRIPTION,
        puts,
        calls,
    };
    if std::env::var_os(UPDATE).is_some() {
        let text = serde_json::to_string_pretty(&file).unwrap() + "\n";
        fs::write(workspace().join(FILE), text).unwrap();
    }
    let recorded: Value = serde_json::from_slice(&read(FILE)).unwrap();
    assert_eq!(
        recorded,
        serde_json::to_value(&file).unwrap(),
        "Run with {UPDATE}=1 to rewrite {FILE} if the change is intended."
    );
}
