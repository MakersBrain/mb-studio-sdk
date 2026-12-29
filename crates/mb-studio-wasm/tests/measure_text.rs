// SPDX-License-Identifier: AGPL-3.0-or-later
//! `measureText` (story E4-14), natively: `mb_studio_wasm::measure_text`.
//!
//! - Each of the 20 text frames of E4-10's frame fixture
//!   (`crates/mb-studio-render/fixtures/layout/frames/document.json`) gives
//!   the `TextMetrics` that `layouts.json` holds for it, and its pieces
//!   tile each line.
//! - Each text frame of the converted goldens
//!   (`tools/convert-v5/fixtures/expected`) gives what `layout_frame` gives
//!   the frame of the document natively, the story filled with the
//!   document's preview record: of their 40 text frames, the one in the
//!   corpus's stand-in face, which the layout reads since story E4-12, and
//!   the 36 in the bitmap face alone, which it lays out on whole dots at the
//!   request's dpi since story E4-11, and the 3 that mix the bitmap face
//!   with an outline face, its cells on whole dots since story E4-51, give
//!   their lines.
//! - Each piece in the bitmap face carries what its cells are drawn with
//!   (decision 19 of the E4 stories): its dot, scale, advance, slant,
//!   underline, its x and its line's baseline in whole dots, and where its
//!   cells are in the bytes beside the JSON, each character's eight rows.
//!   Drawn from its content box placed on dots, the pieces of every frame
//!   with text in the face of the converted goldens light the dots of its
//!   scene's `BitmapText::rectangles`, the 3 stories that mix faces among
//!   them since story E4-51; so do the pieces of frames at 2400 and 2364 dpi
//!   300 mm wide, of underlined and slanted runs at scales 2 and 3 in two
//!   paragraphs, and of a frame with an inset, in the face alone and beside
//!   an outline face.
//! - A character that the run's face lacks is a `missing` piece of its
//!   own, and a control character a `control` piece; a ligature across two
//!   runs is one piece; a line that wraps at a soft hyphen gives the hyphen
//!   of its face on the piece that ends there, its last; a justified line
//!   gives its word spacing.
//! - The editor's table (`table: true`) gives each kept line and its
//!   clusters, in a frame aligned to its top and in a centred one aligned to
//!   its middle or bottom, and the paragraphs laid out and taken from the
//!   cache. Its clusters come beside the JSON as six numbers each (decision
//!   23 of the E4 stories), equal to the objects of
//!   `fixtures/engine-text.json`, its lengths read as `f32`, their flags
//!   marking right-to-left and missing clusters too.
//! - `retainResources` drops a face with its resource, from the engine and
//!   from its font collection.
//! - A record fills the story as `materialize` fills it, derived columns
//!   included, and the result holds the story laid out.
//! - The request's checks: the errors of `fixtures/engine-errors.json` are
//!   tested in `tests/engine_errors.rs`; this file tests where the request's
//!   parts are found and the scale.
//! - `fixtures/engine-text.json` holds what `measureText` returns natively
//!   for the 20 frames and for the cases above, with the faces to put first,
//!   for the Node and Chromium runs to compare with the module's, and for
//!   mb-studio's inline host (story E4-15), each table's clusters listed as
//!   objects and each bitmap piece's cells as arrays of rows. Run with
//!   `UPDATE_ENGINE_TEXT=1` to rewrite it after a change that is meant to
//!   change it.
//!
//! Each test thread has its own store and text engine.
#![cfg(feature = "studio")]

use mb_studio_render::layout::{FontSources, FrameContext, TextEngine, TextFrame, layout_frame};
use mb_studio_render::model::{
    Container, DocumentLimits, Element, OutputProfileKind, StudioDocument, validate,
};
use mb_studio_render::scene::{
    BitmapText, DotClip, Group, Item, SceneOptions, build_page_partial_by_id,
};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use mb_studio_render::template::{self, Options};
use mb_studio_wasm::{
    BITMAP_CELL_BYTES, ErrorCode, StudioError, TABLE_CLUSTER_STRIDE, measure_text,
    text_engine_faces,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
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

/// The members of a cluster of the editor's table, in the order of its
/// numbers in `MeasuredText::clusters` (decision 23 of the E4 stories).
const CLUSTER_MEMBERS: [&str; TABLE_CLUSTER_STRIDE] =
    ["start", "end", "line", "x", "advance", "flags"];

/// What `measureText` returns for `request`, read as one value: `metrics`,
/// parsed; its table's clusters, which a request with `table: true` gets
/// beside the JSON and no other request gets, listed as the objects of
/// `fixtures/engine-text.json` ([`cluster_object`]); and the cells of each
/// piece in the bitmap face, which come beside the JSON as bytes when a
/// piece is in the face, listed as its `bitmap`'s `cells`, eight rows a
/// cell. The JSON's table holds no clusters of its own, and its pieces no
/// cells; each piece's cells follow the last piece's.
fn measure(request: &Value) -> Value {
    let measured = measure_text(&request.to_string())
        .unwrap_or_else(|error| panic!("{}: {}", error.code().as_str(), error.text()));
    let mut metrics: Value = serde_json::from_str(&measured.metrics).unwrap();
    assert_eq!(measured.cells.is_some(), has_bitmap(&metrics), "{request}");
    let cells = measured.cells.unwrap_or_default();
    let mut next = 0;
    for line in metrics["lines"].as_array_mut().unwrap() {
        for piece in line["pieces"].as_array_mut().unwrap() {
            let Some(bitmap) = piece.get_mut("bitmap") else {
                continue;
            };
            let bitmap = bitmap.as_object_mut().unwrap();
            assert!(!bitmap.contains_key("cells"), "the JSON holds cells");
            let first = usize::try_from(bitmap["first"].as_u64().unwrap()).unwrap();
            let count = usize::try_from(bitmap["count"].as_u64().unwrap()).unwrap();
            assert_eq!(first, next, "{request}");
            assert!(count > 0);
            next += count;
            let bytes = &cells[first * BITMAP_CELL_BYTES..next * BITMAP_CELL_BYTES];
            let (rows, rest) = bytes.as_chunks::<BITMAP_CELL_BYTES>();
            assert!(rest.is_empty());
            bitmap.insert("cells".to_owned(), json!(rows));
        }
    }
    assert_eq!(cells.len(), next * BITMAP_CELL_BYTES, "{request}");
    let asked = request.get("table") == Some(&json!(true));
    assert_eq!(measured.clusters.is_some(), asked, "{request}");
    if let Some(clusters) = measured.clusters {
        let table = metrics["table"].as_object_mut().unwrap();
        assert!(!table.contains_key("clusters"), "the JSON holds clusters");
        let (numbers, rest) = clusters.as_chunks::<TABLE_CLUSTER_STRIDE>();
        assert!(rest.is_empty(), "{} numbers", clusters.len());
        let objects = numbers.iter().map(cluster_object).collect();
        table.insert("clusters".to_owned(), Value::Array(objects));
    }
    metrics
}

/// A cluster's six numbers as the object that lists it: its offsets, line
/// and flags as integers, and its x and advance, each an `f32` exactly, as
/// the shortest decimal that reads back as that `f32`, as the JSON writes
/// lengths.
fn cluster_object(numbers: &[f64; TABLE_CLUSTER_STRIDE]) -> Value {
    let mut object = serde_json::Map::new();
    for (member, &number) in CLUSTER_MEMBERS.iter().zip(numbers) {
        let value = if matches!(*member, "x" | "advance") {
            let single = number as f32;
            assert_eq!(f64::from(single), number, "{member} is not an f32");
            serde_json::from_str(&serde_json::to_string(&single).unwrap()).unwrap()
        } else {
            assert!(number >= 0.0 && number.fract() == 0.0, "{member} {number}");
            json!(number as u64)
        };
        object.insert((*member).to_owned(), value);
    }
    Value::Object(object)
}

fn refusal(request: &Value) -> StudioError {
    measure_text(&request.to_string()).expect_err("the request is refused")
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

/// Whether a piece of `metrics` carries the cells of the bitmap face.
fn has_bitmap(metrics: &Value) -> bool {
    metrics["lines"].as_array().unwrap().iter().any(|line| {
        line["pieces"]
            .as_array()
            .unwrap()
            .iter()
            .any(|piece| piece.get("bitmap").is_some())
    })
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
        assert!(!has_bitmap(&metrics), "{id}: a piece in an outline face");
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
/// the document's preview record, at the request's dpi: its lines, as the
/// frame in the corpus's stand-in face does since story E4-12, the frames
/// in the bitmap face alone since story E4-11 and those that mix it with an
/// outline face since story E4-51, or the same refusal at the same font's
/// source.
#[test]
fn every_golden_text_frame_gives_the_native_lines() {
    let mut frames = 0;
    let mut laid_out = 0;
    // The frames laid out in the bitmap face alone, at the request's dpi.
    let mut bitmap = 0;
    // The frames refused for an unreadable font.
    let mut unreadable = 0;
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
                        // The request's dpi, the first profile's.
                        dpi: request["dpi"]
                            .as_u64()
                            .map(|dpi| u16::try_from(dpi).unwrap()),
                    },
                );
                match native {
                    Ok(laid) => {
                        laid_out += 1;
                        bitmap += usize::from(request.get("dpi").is_some());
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
                        // Each piece in the bitmap face carries its cells,
                        // and no other piece does.
                        let in_face = |run: Option<u64>| {
                            let story = &request["story"];
                            let font = run
                                .and_then(|run| story["runs"][run as usize]["font"].as_str())
                                .or(story["defaults"]["font"].as_str());
                            request["fonts"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|candidate| {
                                    candidate["id"].as_str() == font
                                        && candidate["source"].get("builtin").is_some()
                                })
                        };
                        for line in metrics["lines"].as_array().unwrap() {
                            for piece in line["pieces"].as_array().unwrap() {
                                let face = in_face(piece["run"].as_u64());
                                assert_eq!(piece.get("bitmap").is_some(), face, "{at}");
                            }
                        }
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
                        unreadable += 1;
                    }
                }
            }
        }
    }
    eprintln!(
        "{frames} text frames: {laid_out} laid out, {bitmap} of them in the bitmap face, \
         {unreadable} refused"
    );
    assert!(frames > 30, "{frames} text frames");
    assert!(
        laid_out > bitmap,
        "no golden text frame in an outline face is laid out"
    );
    assert!(
        bitmap > 30,
        "{bitmap} golden text frames in the bitmap face are laid out"
    );
}

/// Decision 20's dpi of `document`, the dpi the canvas lays the bitmap face
/// out at, with the profile the canvas shows: the default profile's
/// (`defaultOutput`, else the first profile), else the first `thermal`
/// profile's, else 300.
fn canvas_dpi(document: &StudioDocument) -> (String, u16) {
    let shown = document
        .default_output
        .as_ref()
        .and_then(|id| document.outputs.iter().find(|profile| profile.id == *id))
        .or(document.outputs.first())
        .expect("a profile");
    let dpi = shown
        .dpi
        .or_else(|| {
            document
                .outputs
                .iter()
                .find(|profile| profile.kind == OutputProfileKind::Thermal)
                .and_then(|profile| profile.dpi)
        })
        .unwrap_or(300);
    (shown.id.as_str().to_owned(), u16::try_from(dpi).unwrap())
}

/// Each group of `items`, and of the groups inside them, with its element.
fn element_groups<'s>(items: &'s [Item], groups: &mut Vec<&'s Group>) {
    for item in items {
        if let Item::Group(group) = item {
            if group.element.is_some() {
                groups.push(group);
            }
            element_groups(&group.items, groups);
        }
    }
}

/// The scene's placement of a box on dots (`scene::code::placement`), as
/// `docs/engine-api.md` gives it: from `start` micrometres, `length`
/// micrometres long, at `dpi`, its first dot and its length in dots, the
/// length `max(1, rha(length * dpi / 25400))` and the centre
/// `rha((2 * start + length) * dpi / 50800)`, the box starting half its
/// length, rounded down, before the centre, where `rha` rounds halves away
/// from zero.
fn placed_on_dots(start: i64, length: u64, dpi: u16) -> (i64, i64) {
    let rha = |n: i128, d: i128| {
        let rounded = (n.abs() + d / 2) / d;
        if n < 0 { -rounded } else { rounded }
    };
    let (start, length, dpi) = (i128::from(start), i128::from(length), i128::from(dpi));
    let dots = rha(length * dpi, 25_400).max(1);
    let centre = rha((2 * start + length) * dpi, 50_800);
    (
        i64::try_from(centre - dots / 2).unwrap(),
        i64::try_from(dots).unwrap(),
    )
}

/// How far a bitmap piece's x or baseline in micrometres, read on the dots
/// of `dpi` (`x * dpi / 25400`), may lie from its whole dots: a tenth of a
/// micrometre at 2400 dpi, within which the layout's `f32` keeps a box
/// narrower than a metre. It lies 0.00063 dots from them for the x of the
/// frame 300 mm wide at 2400 dpi, 0.0031 dots for the baseline of the frame
/// 300 mm tall, the farthest of these frames, and within 0.00001 dots in
/// the corpus. Divided by the dot rounded to nanometres instead, the x of
/// the first is 0.89 dots off, and rounds to the dot after its own, as does
/// the baseline of the second.
const WHOLE_DOTS: f64 = 0.01;

/// The dots that the pieces of `metrics`, a frame in the bitmap face laid
/// out at `dpi`, draw, as the canvas draws them (story E4-37): each line's
/// pieces from the content box's top left corner at `origin`, in dots of
/// the page, each cell's lit bits `scale` dots square from its piece's x and
/// the line's baseline, whole dots, each row of dots shifted by the slant,
/// then the underline, all clipped to the frame's box on dots, `clip`.
/// Each piece's x and its line's baseline in micrometres lie on those dots,
/// within [`WHOLE_DOTS`].
fn piece_dots(
    metrics: &Value,
    dpi: u16,
    origin: (i64, i64),
    clip: DotClip,
) -> BTreeSet<(i64, i64)> {
    let mut dots = BTreeSet::new();
    let right = clip.x + clip.width;
    let bottom = clip.height.map_or(i64::MAX, |height| clip.y + height);
    let mut light = |x: i64, y: i64| {
        if (clip.x..right).contains(&x) && (clip.y..bottom).contains(&y) {
            dots.insert((x, y));
        }
    };
    for line in metrics["lines"].as_array().unwrap() {
        // A piece in an outline face draws glyphs (story E4-51).
        let in_face = line["pieces"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|piece| piece.get("bitmap").is_some());
        for piece in in_face {
            let bitmap = &piece["bitmap"];
            let whole = |micrometres: &Value, dots: &Value| {
                let exact = micrometres.as_f64().unwrap() * f64::from(dpi) / 25_400.0;
                let dots = dots.as_i64().unwrap();
                #[allow(clippy::cast_precision_loss)]
                let off = (exact - dots as f64).abs();
                assert!(off < WHOLE_DOTS, "{exact} dots, not {dots}");
                dots
            };
            let baseline = origin.1 + whole(&line["baseline"], &bitmap["baseline"]);
            let left = origin.0 + whole(&piece["x"], &bitmap["x"]);
            let scale = bitmap["scale"].as_i64().unwrap();
            let advance = bitmap["advance"].as_i64().unwrap();
            let slant = bitmap["slant"].as_i64().unwrap();
            let cells = bitmap["cells"].as_array().unwrap();
            assert_eq!(
                u64::try_from(cells.len()).unwrap(),
                bitmap["count"].as_u64().unwrap()
            );
            let side = 8 * scale;
            for (index, cell) in (0_i64..).zip(cells) {
                let rows = cell.as_array().unwrap();
                assert_eq!(rows.len(), 8);
                let x = left + index * advance;
                let top = baseline - side;
                for (row, bits) in (0_i64..).zip(rows) {
                    let bits = bits.as_u64().unwrap();
                    for column in 0..8 {
                        if bits & (1 << column) == 0 {
                            continue;
                        }
                        for down in 0..scale {
                            let y = top + row * scale + down;
                            let shift = (baseline - y) * slant / 1000;
                            for across in 0..scale {
                                light(x + column * scale + across + shift, y);
                            }
                        }
                    }
                }
            }
            if let Some(thickness) = bitmap.get("underline") {
                let width = i64::try_from(cells.len()).unwrap() * advance;
                for y in baseline..baseline + thickness.as_i64().unwrap() {
                    for x in left..left + width {
                        light(x, y);
                    }
                }
            }
        }
    }
    dots
}

/// What [`compare_with_scene`] found.
#[derive(Default)]
struct Compared {
    /// The groups whose dots were compared.
    drawn: usize,
    /// The frames that mix the bitmap face with an outline face, compared
    /// too (story E4-51).
    mixed: Vec<String>,
    /// The frames in the face that the scene draws no cells for.
    undrawn: Vec<String>,
    /// The underline thicknesses drawn.
    underlines: BTreeSet<u64>,
}

/// Decision 19's criterion for the frames in the bitmap face of
/// `document`, `value` its JSON, named `name`: filled with its preview
/// record, as the canvas shows it, its scene built through the profile the
/// canvas shows, at decision 20's dpi, which the request passes, the dots
/// drawn from each frame's pieces are those of its scene's
/// `BitmapText::rectangles`, and each piece carries the scene's dot. The
/// pieces are drawn from the content box, which is the frame's box, the
/// scene's clip, for a frame without an inset, and otherwise the content box
/// placed by [`placed_on_dots`], the frame's box placed so being the clip.
/// A frame that mixes the face with an outline face (story E4-51) is
/// compared the same way, its pieces in the face alone drawing cells, its
/// outline faces put into the module's store first.
fn compare_with_scene(
    name: &str,
    document: &StudioDocument,
    value: &Value,
    compared: &mut Compared,
) {
    for resource in value["resources"].as_array().into_iter().flatten() {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(resource["dataBase64"].as_str().unwrap())
            .unwrap();
        let sha256 = resource["sha256"].as_str().unwrap();
        let media = resource["mediaType"].as_str().unwrap();
        mb_studio_wasm::put_resource(sha256, media, bytes).unwrap();
    }
    let record: Option<BTreeMap<String, String>> = value["data"].get("records").map(|records| {
        let index = value["data"]["previewRecord"].as_u64().unwrap_or(0) as usize;
        serde_json::from_value(records[index].clone()).unwrap()
    });
    let filled = match &record {
        Some(record) => {
            template::materialize(document, record, Options::default())
                .unwrap_or_else(|error| panic!("{name}: {error}"))
                .document
        }
        None => document.clone(),
    };
    let (profile, dpi) = canvas_dpi(&filled);
    for (p, page) in filled.pages.iter().enumerate() {
        let (scene, _) = build_page_partial_by_id(
            &filled,
            page.id.as_str(),
            &profile,
            &SceneOptions::default(),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut groups = Vec::new();
        element_groups(&scene.items, &mut groups);
        let elements = value["pages"][p]["elements"].as_array().unwrap();
        for (e, element) in elements.iter().enumerate() {
            if element["type"] != "text" {
                continue;
            }
            let at = format!("{name} page {p} element {e} ({})", element["story"]);
            let mut request = frame_request(value, elements, element);
            let builtin = |font: &Value| font["source"].get("builtin").is_some();
            let fonts = request["fonts"].as_array().unwrap();
            if !fonts.iter().any(builtin) {
                continue;
            }
            if !fonts.iter().all(builtin) {
                compared.mixed.push(format!("{name} {}", element["story"]));
            }
            request["dpi"] = json!(dpi);
            if let Some(record) = &record {
                request["record"] = json!(record);
                if let Some(derived) = value["data"].get("derived") {
                    request["derived"] = derived.clone();
                }
            }
            let metrics = measure(&request);
            let inset = element
                .get("inset")
                .map_or(0, |inset| inset.as_u64().unwrap());
            let mut shown = false;
            for group in groups.iter().filter(|group| group.element == Some(e)) {
                let texts: Vec<&BitmapText> = group
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        Item::BitmapText(text) => Some(text),
                        _ => None,
                    })
                    .collect();
                let Some(first) = texts.first() else {
                    continue;
                };
                shown = true;
                let clip = first.clip.expect("a text frame's clip");
                let origin = if inset == 0 {
                    (clip.x, clip.y)
                } else {
                    // A frame of a page's own elements, unturned.
                    let transform = &element["transform"];
                    let start = |member: &str| transform[member].as_i64().unwrap();
                    let length = |member: &str| transform[member].as_u64().unwrap();
                    assert_eq!(
                        placed_on_dots(start("x"), length("width"), dpi),
                        (clip.x, clip.width),
                        "{at}"
                    );
                    let inside = |start: i64, length: u64| {
                        placed_on_dots(
                            start + i64::try_from(inset).unwrap(),
                            length.saturating_sub(2 * inset),
                            dpi,
                        )
                        .0
                    };
                    (
                        inside(start("x"), length("width")),
                        inside(start("y"), length("height")),
                    )
                };
                let mut scene_dots = BTreeSet::new();
                for text in &texts {
                    assert_eq!(text.clip, Some(clip), "{at}");
                    for rectangle in text.rectangles() {
                        for y in rectangle.y..rectangle.y + rectangle.height {
                            for x in rectangle.x..rectangle.x + rectangle.width {
                                scene_dots.insert((x, y));
                            }
                        }
                    }
                }
                for line in metrics["lines"].as_array().unwrap() {
                    let in_face = line["pieces"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|piece| piece.get("bitmap").is_some());
                    for piece in in_face {
                        let bitmap = &piece["bitmap"];
                        assert_eq!(bitmap["dot"].as_f64(), Some(first.dot), "{at}");
                        let scale = bitmap["scale"].as_u64().unwrap();
                        let lit = bitmap["cells"].as_array().unwrap().iter().any(|cell| {
                            cell.as_array()
                                .is_some_and(|rows| rows.iter().any(|row| row != 0))
                        });
                        assert!(
                            !lit || texts.iter().any(|text| u64::from(text.scale) == scale),
                            "{at}: scale {scale}"
                        );
                        if let Some(thickness) = bitmap.get("underline") {
                            compared.underlines.insert(thickness.as_u64().unwrap());
                        }
                    }
                }
                assert!(!scene_dots.is_empty(), "{at}");
                assert_eq!(piece_dots(&metrics, dpi, origin, clip), scene_dots, "{at}");
                compared.drawn += 1;
            }
            if !shown {
                compared
                    .undrawn
                    .push(format!("{name} {}", element["story"]));
            }
        }
    }
}

/// Decision 19's criterion for E4-14: for each frame in the bitmap face of
/// the corpus, the dots drawn from its pieces are those of the scene's
/// `BitmapText::rectangles` for it ([`compare_with_scene`]), the stories
/// that mix the bitmap face with an outline face (`text`'s `runs` and
/// `runs-shared-face`, `resources`' `shared-face`) among them since story
/// E4-51. The frames the scene draws no cells for are left out: the hidden
/// ones of `common` and `groups`, and the two of `groups` in zones below
/// its page, whose cells cannot show on it.
#[test]
fn the_bitmap_pieces_draw_the_dots_of_the_scene() {
    let mut compared = Compared::default();
    let mut entries: Vec<_> = fs::read_dir(workspace().join(CORPUS))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".mbs.json"))
        .collect();
    entries.sort();
    for name in entries {
        let (document, value) = golden(&format!("{CORPUS}/{name}"));
        compare_with_scene(&name, &document, &value, &mut compared);
    }
    // Every group with cells, those that `layout_bitmap.rs` holds to their
    // scene's cells: 35 frames, `media-rectangle`'s `in-zone` drawn twice,
    // by its zone and by the zone that clones it, the 3 that mix faces
    // among them.
    assert_eq!(compared.drawn, 36);
    assert_eq!(
        compared.mixed,
        [
            "resources.mbs.json \"shared-face\"",
            "text.mbs.json \"runs\"",
            "text.mbs.json \"runs-shared-face\"",
        ]
    );
    assert_eq!(
        compared.undrawn,
        [
            "common.mbs.json \"text-aspect\"",
            "groups.mbs.json \"hidden-hidden\"",
            "groups.mbs.json \"zone-inherits\"",
            "groups.mbs.json \"zone-own\"",
        ]
    );
}

/// A document of one page `width` by `height` micrometres, output at `dpi`,
/// whose text frames are `elements`, each with a story of `stories`, in the
/// bitmap face, `bitmap-8x8`.
fn bitmap_document(
    dpi: u16,
    width: u64,
    height: u64,
    elements: Value,
    stories: Value,
) -> (StudioDocument, Value) {
    corpus_document("sdk-v5-text", dpi, [width, height], elements, stories)
}

/// [`bitmap_document`] with the `text` golden's fonts: `bitmap-8x8` and the
/// corpus's outline face, `font-demo`, whose resource it holds, for stories
/// that mix the two (story E4-51).
fn mixed_document(
    dpi: u16,
    width: u64,
    height: u64,
    elements: Value,
    stories: Value,
) -> (StudioDocument, Value) {
    corpus_document("text", dpi, [width, height], elements, stories)
}

/// The golden `name` of the corpus with one page `size` micrometres, output
/// at `dpi`, whose elements are `elements` and stories `stories`.
fn corpus_document(
    name: &str,
    dpi: u16,
    size: [u64; 2],
    elements: Value,
    stories: Value,
) -> (StudioDocument, Value) {
    let [width, height] = size;
    let mut value = json_file(&format!("{CORPUS}/{name}.mbs.json"));
    value["outputs"][0]["dpi"] = json!(dpi);
    value["pages"][0]["size"] = json!({ "width": width, "height": height });
    value["pages"][0]["elements"] = elements;
    value["stories"] = stories;
    let bytes = serde_json::to_vec(&value).unwrap();
    let document = validate(&bytes, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"));
    (document, value)
}

/// A text frame of [`bitmap_document`], unturned, with no inset unless
/// `inset` is given.
fn bitmap_frame(id: &str, transform: [u64; 4], overflow: &str, inset: u64) -> Value {
    let [x, y, width, height] = transform;
    json!({
        "id": id, "type": "text", "story": id, "overflow": overflow, "inset": inset,
        "verticalAlign": "top", "locked": false, "opacity": 1000, "visible": true,
        "transform": { "x": x, "y": y, "width": width, "height": height, "rotation": 0 },
    })
}

/// The criterion where the corpus does not reach (review of decision 19's
/// change): a right-aligned `x` in a frame 300 mm wide at 2400 and 2364 dpi,
/// whose piece's x is some 28,000 dots right of the content box's left
/// edge, where the micrometres divided by the dot rounded to nanometres give
/// the dot after it; underlined and slanted runs at scales 3 and 2 in two
/// paragraphs, whose underlines are 3 and 2 dots thick; frames with an
/// inset that is not whole dots, at 203 and 1200 dpi, laid out in their
/// content boxes; and a bottom-aligned `x` some 300 mm down at 2400 dpi,
/// whose baseline divided by the dot gives the dot after it (X04 of the
/// review, [`low_baseline`]). Each again with its runs in the face beside
/// the corpus's outline face (story E4-51).
#[test]
fn the_bitmap_pieces_draw_the_dots_of_the_scene_where_the_corpus_does_not_reach() {
    let mut compared = Compared::default();
    let (document, value) = bitmap_document(
        2400,
        30_000,
        310_000,
        json!([low_frame()]),
        json!([{ "id": "low", "text": "x",
            "defaults": { "font": "bitmap-8x8", "size": 2000 } }]),
    );
    compare_with_scene("low x at 2400 dpi", &document, &value, &mut compared);
    low_baseline(&value, 2400);
    for (dpi, dots) in [(2400, 28_162), (2364, 27_737)] {
        let (document, value) = bitmap_document(
            dpi,
            310_000,
            30_000,
            json!([bitmap_frame("far", [0, 0, 300_000, 20_000], "no-wrap", 0)]),
            json!([{ "id": "far", "text": "x",
                "defaults": { "font": "bitmap-8x8", "size": 2000, "align": "right" } }]),
        );
        compare_with_scene(
            &format!("far x at {dpi} dpi"),
            &document,
            &value,
            &mut compared,
        );
        let elements = value["pages"][0]["elements"].as_array().unwrap();
        let mut request = frame_request(&value, elements, &elements[0]);
        request["dpi"] = json!(dpi);
        let metrics = measure(&request);
        assert_eq!(
            metrics["lines"][0]["pieces"][0]["bitmap"]["x"], dots,
            "{dpi} dpi"
        );
    }
    let (document, value) = bitmap_document(
        203,
        63_500,
        33_900,
        json!([
            bitmap_frame("runs", [1250, 2500, 40_000, 20_000], "word-wrap", 0),
            bitmap_frame("inset", [3027, 23_013, 30_013, 9000], "word-wrap", 1027),
        ]),
        json!([
            { "id": "runs", "text": "Ab\ncd ef",
              "defaults": { "font": "bitmap-8x8", "size": 2000, "lineHeight": 1200 },
              "runs": [
                  { "text": "Ab\n", "size": 3000, "underline": true },
                  { "text": "cd ef", "italic": true, "underline": true },
              ] },
            { "id": "inset", "text": "Mug caf\u{e9}",
              "defaults": { "font": "bitmap-8x8", "size": 1500, "underline": true } },
        ]),
    );
    compare_with_scene(
        "runs and inset at 203 dpi",
        &document,
        &value,
        &mut compared,
    );
    let (document, value) = bitmap_document(
        1200,
        43_213,
        23_278,
        json!([bitmap_frame(
            "inset",
            [14_028, 135, 3021, 21_221],
            "auto-height",
            1027
        )]),
        json!([{ "id": "inset", "text": "x\nab",
            "defaults": { "font": "bitmap-8x8", "size": 1000, "underline": true } }]),
    );
    compare_with_scene("inset at 1200 dpi", &document, &value, &mut compared);
    assert_eq!(compared.drawn, 6);
    assert!(compared.mixed.is_empty() && compared.undrawn.is_empty());
    assert!(
        compared.underlines.contains(&2) && compared.underlines.contains(&3),
        "{:?}",
        compared.underlines
    );

    // The same frames beside the corpus's outline face (story E4-51), its
    // glyphs of `A` before each run in the bitmap face.
    let mut compared = Compared::default();
    let (document, value) = mixed_document(
        2400,
        30_000,
        310_000,
        json!([low_frame()]),
        json!([{ "id": "low", "text": "A x",
            "defaults": { "font": "font-demo", "size": 2000 },
            "runs": [{ "text": "A " }, { "text": "x", "font": "bitmap-8x8" }] }]),
    );
    compare_with_scene(
        "low x beside A at 2400 dpi",
        &document,
        &value,
        &mut compared,
    );
    low_baseline(&value, 2400);
    for dpi in [2400, 2364] {
        let (document, value) = mixed_document(
            dpi,
            310_000,
            30_000,
            json!([bitmap_frame("far", [0, 0, 300_000, 20_000], "no-wrap", 0)]),
            json!([{ "id": "far", "text": "AA x",
                "defaults": { "font": "font-demo", "size": 2000, "align": "right" },
                "runs": [{ "text": "AA " }, { "text": "x", "font": "bitmap-8x8" }] }]),
        );
        compare_with_scene(
            &format!("far x beside A at {dpi} dpi"),
            &document,
            &value,
            &mut compared,
        );
    }
    let (document, value) = mixed_document(
        203,
        63_500,
        33_900,
        json!([
            bitmap_frame("runs", [1250, 2500, 40_000, 20_000], "word-wrap", 0),
            bitmap_frame("inset", [3027, 23_013, 30_013, 9000], "word-wrap", 1027),
        ]),
        json!([
            { "id": "runs", "text": "A b\nA cd ef",
              "defaults": { "font": "font-demo", "size": 2000, "lineHeight": 1200 },
              "runs": [
                  { "text": "A " },
                  { "text": "b\n", "font": "bitmap-8x8", "size": 3000, "underline": true },
                  { "text": "A " },
                  { "text": "cd ef", "font": "bitmap-8x8", "italic": true, "underline": true },
              ] },
            { "id": "inset", "text": "A Mug caf\u{e9}",
              "defaults": { "font": "font-demo", "size": 1500 },
              "runs": [
                  { "text": "A " },
                  { "text": "Mug caf\u{e9}", "font": "bitmap-8x8", "underline": true },
              ] },
        ]),
    );
    compare_with_scene(
        "runs and inset beside A at 203 dpi",
        &document,
        &value,
        &mut compared,
    );
    let (document, value) = mixed_document(
        1200,
        43_213,
        23_278,
        json!([bitmap_frame(
            "inset",
            [14_028, 135, 3021, 21_221],
            "auto-height",
            1027
        )]),
        json!([{ "id": "inset", "text": "A x\nab",
            "defaults": { "font": "font-demo", "size": 1000, "underline": true },
            "runs": [{ "text": "A " }, { "text": "x\nab", "font": "bitmap-8x8" }] }]),
    );
    compare_with_scene(
        "inset beside A at 1200 dpi",
        &document,
        &value,
        &mut compared,
    );
    assert_eq!(compared.drawn, 6);
    assert_eq!(compared.mixed.len(), 6, "{:?}", compared.mixed);
    assert!(compared.undrawn.is_empty(), "{:?}", compared.undrawn);
    assert!(
        compared.underlines.contains(&2) && compared.underlines.contains(&3),
        "{:?}",
        compared.underlines
    );
}

/// A bottom-aligned frame 300 mm tall, for [`low_baseline`].
fn low_frame() -> Value {
    let mut frame = bitmap_frame("low", [0, 0, 20_000, 300_000], "no-wrap", 0);
    frame["verticalAlign"] = json!("bottom");
    frame
}

/// X04 of the review of decision 19's change: the first line of the frame
/// of `value` at `dpi` is so far down that its baseline's micrometres
/// divided by the dot rounded to nanometres give another dot than they give
/// at `dpi`, and its first piece in the bitmap face carries the second.
fn low_baseline(value: &Value, dpi: u16) {
    let elements = value["pages"][0]["elements"].as_array().unwrap();
    let mut request = frame_request(value, elements, &elements[0]);
    request["dpi"] = json!(dpi);
    let metrics = measure(&request);
    let line = &metrics["lines"][0];
    let bitmap = line["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|piece| piece.get("bitmap"))
        .expect("a piece in the bitmap face");
    let micrometres = line["baseline"].as_f64().unwrap();
    let at_dpi = (micrometres * f64::from(dpi) / 25_400.0).round();
    let by_dot = (micrometres / bitmap["dot"].as_f64().unwrap()).round();
    assert_ne!(at_dpi, by_dot, "{micrometres} µm");
    assert_eq!(
        bitmap["baseline"].as_f64(),
        Some(at_dpi),
        "{micrometres} µm"
    );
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

/// The `(start, end)` UTF-16 ranges of the pieces of line `line`, with
/// whether each is `missing` and whether it is `control`.
fn piece_kinds(metrics: &Value, line: usize) -> Vec<(u64, u64, bool, bool)> {
    metrics["lines"][line]["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|piece| {
            (
                piece["start"].as_u64().unwrap(),
                piece["end"].as_u64().unwrap(),
                piece.get("missing") == Some(&json!(true)),
                piece.get("control") == Some(&json!(true)),
            )
        })
        .collect()
}

/// A control character, such as a tab, which the scene draws as nothing
/// (story E4-12), is a piece of its own marked `control`, never `missing`,
/// so that the canvas draws nothing there either.
#[test]
fn a_control_character_is_a_piece_that_draws_nothing() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    for (text, control) in [("a\tb", "\t"), ("a\u{7}b", "\u{7}")] {
        let request = json!({
            "frame": frame_value("no-wrap", 80_000, 10_000),
            "story": story_value(text, json!({}), Value::Null),
            "fonts": [font],
        });
        let metrics = measure(&request);
        check_pieces(text, &metrics);
        assert_eq!(
            piece_kinds(&metrics, 0),
            [
                (0, 1, false, false),
                (1, 2, false, true),
                (2, 3, false, false)
            ],
            "{control:?}"
        );
        let mut table = request.clone();
        table["table"] = json!(true);
        let clusters = measure(&table)["table"]["clusters"].clone();
        // CONTROL (64), and not MISSING (32).
        assert_eq!(
            clusters[1]["flags"].as_u64().unwrap() & 96,
            64,
            "{control:?}"
        );
    }
}

/// A ligature whose clusters are of two runs is one piece, of the run of
/// its first cluster, which holds its glyph: DejaVu Sans's "fi", its `i` in
/// a run of another colour.
#[test]
fn a_ligature_across_two_runs_is_one_piece() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let runs = json!([{ "text": "f" }, { "text": "i", "color": "#ff0000" }]);
    let request = json!({
        "frame": frame_value("no-wrap", 80_000, 10_000),
        "story": story_value("fi", json!({}), runs),
        "fonts": [font],
        "table": true,
    });
    let metrics = measure(&request);
    check_pieces("fi", &metrics);
    let clusters = metrics["table"]["clusters"].as_array().unwrap();
    assert_eq!(clusters.len(), 2, "{metrics}");
    // LIGATURE_CONTINUATION (16): the face joins "fi" across the runs.
    assert_eq!(clusters[1]["flags"].as_u64().unwrap() & 16, 16, "{metrics}");
    let pieces = metrics["lines"][0]["pieces"].as_array().unwrap();
    assert_eq!(pieces.len(), 1, "{metrics}");
    assert_eq!(
        (&pieces[0]["start"], &pieces[0]["end"], &pieces[0]["run"]),
        (&json!(0), &json!(2), &json!(0))
    );
}

/// A line that wraps at a soft hyphen and holds pieces of two runs carries
/// the hyphen on its last piece only.
#[test]
fn the_hyphen_is_on_the_last_piece_of_its_line() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let text = "pottery wheel\u{ad}thrown mugs";
    let runs = json!([
        { "text": "pottery " },
        { "text": "wheel\u{ad}thrown mugs", "color": "#336699" },
    ]);
    let request = json!({
        "frame": frame_value("word-wrap", 32_000, 30_000),
        "story": story_value(text, json!({}), runs),
        "fonts": [font],
    });
    let metrics = measure(&request);
    check_pieces("two runs", &metrics);
    let pieces = metrics["lines"][0]["pieces"].as_array().unwrap();
    let found: Vec<(u64, u64, u64, Option<&str>)> = pieces
        .iter()
        .map(|piece| {
            (
                piece["start"].as_u64().unwrap(),
                piece["end"].as_u64().unwrap(),
                piece["run"].as_u64().unwrap(),
                piece.get("hyphen").and_then(Value::as_str),
            )
        })
        .collect();
    assert_eq!(found, [(0, 8, 0, None), (8, 14, 1, Some("\u{2010}"))]);
}

/// A `null` record, locale, date, scale or table is refused as a request
/// that is not `TextFrameRequest`, as `null` for a part is refused by its
/// schema definition.
#[test]
fn a_null_member_is_refused() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let base = json!({
        "frame": frame_value("word-wrap", 40_000, 20_000),
        "story": story_value("Mug", json!({}), Value::Null),
        "fonts": [font],
    });
    for member in ["record", "locale", "currentDate", "scale", "table"] {
        let mut request = base.clone();
        request[member] = Value::Null;
        assert_eq!(
            refusal(&request).code(),
            ErrorCode::RequestInvalidJson,
            "{member}"
        );
    }
    for member in ["derived", "path", "dpi"] {
        let mut request = base.clone();
        request[member] = Value::Null;
        let error = refusal(&request);
        assert_eq!(error.code(), ErrorCode::DocumentInvalid, "{member}");
        assert_eq!(field(&error), Some(format!("/{member}").as_str()));
    }
}

/// `retainResources` drops the engine's face with its resource, and makes
/// the engine's font collection anew without it: the frame is then
/// `resource.missing`, and lays out as before once the face is put back; a
/// face kept stays.
#[test]
fn a_face_goes_with_its_resource() {
    let book = put_face("f400", "dejavu-sans-400.ttf");
    let bold = put_face("f700", "dejavu-sans-700.ttf");
    let request = |font: &Value| {
        json!({
            "frame": frame_value("word-wrap", 40_000, 20_000),
            "story": story_value(
                "Speckled stoneware mug",
                json!({ "font": font["id"] }),
                Value::Null,
            ),
            "fonts": [font],
        })
    };
    let first = measure(&request(&book));
    let bold_first = measure(&request(&bold));
    // (faces, the font collection's families)
    assert_eq!(text_engine_faces(), (2, 2));
    let keep = json!([bold["source"]["resource"]]).to_string();
    mb_studio_wasm::retain_resources(&keep).unwrap();
    assert_eq!(text_engine_faces(), (1, 1));
    let error = refusal(&request(&book));
    assert_eq!(error.code(), ErrorCode::ResourceMissing);
    assert_eq!(field(&error), Some("/fonts/0/source/resource"));
    assert_eq!(measure(&request(&bold)), bold_first);
    assert_eq!(text_engine_faces(), (1, 1));
    put_face("f400", "dejavu-sans-400.ttf");
    assert_eq!(measure(&request(&book)), first);
    assert_eq!(text_engine_faces(), (2, 2));
    // Keeping both drops nothing.
    let keep = json!([book["source"]["resource"], bold["source"]["resource"]]).to_string();
    mb_studio_wasm::retain_resources(&keep).unwrap();
    assert_eq!(text_engine_faces(), (2, 2));
    mb_studio_wasm::retain_resources("[]").unwrap();
    assert_eq!(text_engine_faces(), (0, 0));
}

/// Checks the editor's table of `metrics`, the result for a story of
/// `text` (task 6): each kept line with its box, baseline, x, width and
/// paragraph, as `lines` gives the same line, its x where its first piece
/// starts; its clusters, left to right, tiling its text from its x; and the
/// flags of a space, a word's start and a soft wrap. Returns the lines'
/// paragraphs.
fn check_table(text: &str, metrics: &Value) -> Vec<u64> {
    let lines = metrics["lines"].as_array().unwrap();
    let table = &metrics["table"];
    let table_lines = table["lines"].as_array().unwrap();
    assert_eq!(table_lines.len(), lines.len());
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut paragraphs = Vec::new();
    for (index, (line, row)) in lines.iter().zip(table_lines).enumerate() {
        for key in ["start", "end", "baseline", "width"] {
            assert_eq!(line[key], row[key], "line {index} {key}");
        }
        let (top, height, baseline) = (
            length(&row["top"]),
            length(&row["height"]),
            length(&row["baseline"]),
        );
        assert!(top < baseline && baseline <= top + height, "line {index}");
        assert_eq!(
            length(&row["x"]),
            length(&line["pieces"][0]["x"]),
            "line {index}"
        );
        paragraphs.push(row["paragraph"].as_u64().unwrap());
        let clusters: Vec<&Value> = table["clusters"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|cluster| cluster["line"] == index)
            .collect();
        let mut start = row["start"].as_u64().unwrap();
        let mut x = length(&row["x"]);
        for cluster in &clusters {
            assert_eq!(cluster["start"].as_u64(), Some(start), "line {index}");
            start = cluster["end"].as_u64().unwrap();
            assert!((length(&cluster["x"]) - x).abs() < 0.01, "line {index}");
            x = length(&cluster["x"]) + length(&cluster["advance"]);
        }
        assert_eq!(row["end"].as_u64(), Some(start), "line {index}");
        let flags = |cluster: &Value| cluster["flags"].as_u64().unwrap();
        let last = clusters.last().unwrap();
        let wraps =
            index + 1 < lines.len() && table_lines[index + 1]["paragraph"] == row["paragraph"];
        // SOFT_WRAP (8) on a wrapped line's last cluster only.
        assert_eq!(flags(last) & 8 == 8, wraps, "line {index}");
        assert!(
            clusters[..clusters.len() - 1]
                .iter()
                .all(|c| flags(c) & 8 == 0)
        );
        // A word starts (4) at a paragraph's first cluster.
        if index == 0 || table_lines[index - 1]["paragraph"] != row["paragraph"] {
            assert_eq!(flags(clusters[0]) & 4, 4, "line {index}");
        }
        for cluster in &clusters {
            let character = &units[cluster["start"].as_u64().unwrap() as usize
                ..cluster["end"].as_u64().unwrap() as usize];
            // SPACE (2) on a space, and on nothing else.
            assert_eq!(flags(cluster) & 2 == 2, character == [32], "line {index}");
        }
    }
    paragraphs
}

/// The editor's table (task 6), as [`check_table`] checks it, in a frame
/// aligned to its top; a soft hyphen's hyphen; the paragraphs laid out and
/// taken from the cache; and, in a centred frame aligned to its middle or
/// its bottom, lines whose x and top follow the alignment.
#[test]
fn the_table_gives_each_kept_line_and_its_clusters() {
    let font = put_face("f400", "dejavu-sans-400.ttf");
    let text = "Speckled stoneware mug, wheel\u{ad}thrown and fired.\nMatte white glaze inside";
    let mut request = json!({
        "frame": frame_value("word-wrap", 30_000, 60_000),
        "story": story_value(text, json!({ "align": "justify" }), Value::Null),
        "fonts": [font],
    });
    let plain = measure(&request);
    assert!(plain.get("table").is_none());
    let text = text.replace("Matte", "Satin");
    request["story"]["text"] = json!(text);
    request["table"] = json!(true);
    let metrics = measure(&request);
    let lines = metrics["lines"].as_array().unwrap();
    let table = &metrics["table"];
    assert!(lines.len() > 3, "{metrics}");
    let paragraphs = check_table(&text, &metrics);
    assert_eq!(paragraphs.first(), Some(&0));
    assert_eq!(paragraphs.last(), Some(&1));
    assert!(paragraphs.is_sorted());
    // The soft hyphen a line wraps at holds the hyphen's width.
    let shy = table["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cluster| cluster["start"] == 29)
        .unwrap();
    assert_eq!(shy["end"], 30);
    assert_eq!(shy["flags"].as_u64().unwrap() & 8, 8, "{metrics}");
    assert!(length(&shy["advance"]) > 500.0, "{metrics}");
    // The first paragraph came from the cache, the changed one was laid out.
    assert_eq!(
        (&table["layouts"], &table["cached"]),
        (&json!(1), &json!(1))
    );
    let again = measure(&request);
    assert_eq!(
        (&again["table"]["layouts"], &again["table"]["cached"]),
        (&json!(0), &json!(2))
    );
    // A centred frame aligned to its middle or bottom, with an inset: each
    // line starts right of the content box's left edge, where its first
    // piece starts, and its box and baseline lie where `lines` puts its
    // baseline, the first line's top half the space the story leaves in the
    // content box, or all of it.
    for (vertical, share) in [("middle", 0.5), ("bottom", 1.0)] {
        let mut placed = request.clone();
        placed["frame"]["verticalAlign"] = json!(vertical);
        placed["frame"]["inset"] = json!(1_000);
        placed["story"]["defaults"]["align"] = json!("center");
        let metrics = measure(&placed);
        check_table(&text, &metrics);
        let rows = metrics["table"]["lines"].as_array().unwrap();
        let space = (60_000.0 - 2_000.0) - (length(&metrics["height"]) - 2_000.0);
        assert!(space > 10_000.0, "{vertical}: {metrics}");
        assert!(
            (length(&rows[0]["top"]) - space * share).abs() < 0.5,
            "{vertical}: {metrics}"
        );
        assert!(
            rows.iter().all(|row| length(&row["x"]) > 0.0),
            "{vertical}: {metrics}"
        );
    }
    // A frame that drops lines gives only the lines it keeps.
    request["frame"]["transform"]["height"] = json!(9_000);
    let clipped = measure(&request);
    assert_eq!(
        clipped["table"]["lines"].as_array().unwrap().len(),
        clipped["lines"].as_array().unwrap().len()
    );
    assert!(clipped["lines"].as_array().unwrap().len() < lines.len());
}

/// The cells that `expected`, a result of `fixtures/engine-text.json`,
/// lists in its bitmap pieces, taken out of it, as the bytes `measureText`
/// gives beside the JSON (review of decision 19's change): each piece's,
/// from cell `first` on, eight bytes a cell; `None` when no piece is in the
/// bitmap face.
fn listed_cells(expected: &mut Value) -> Option<Vec<u8>> {
    let mut bytes: Option<Vec<u8>> = None;
    for line in expected["lines"].as_array_mut().unwrap() {
        for piece in line["pieces"].as_array_mut().unwrap() {
            let Some(bitmap) = piece.get_mut("bitmap") else {
                continue;
            };
            let bitmap = bitmap.as_object_mut().unwrap();
            let cells = bitmap.remove("cells").expect("listed cells");
            let bytes = bytes.get_or_insert_default();
            assert_eq!(
                bitmap["first"].as_u64(),
                Some(u64::try_from(bytes.len() / BITMAP_CELL_BYTES).unwrap())
            );
            for rows in cells.as_array().unwrap() {
                let rows = rows.as_array().unwrap();
                assert_eq!(rows.len(), BITMAP_CELL_BYTES);
                bytes.extend(
                    rows.iter()
                        .map(|row| u8::try_from(row.as_u64().unwrap()).unwrap()),
                );
            }
        }
    }
    bytes
}

/// Decision 23 of the E4 stories: with `table: true`, `measureText` gives
/// the table's clusters beside the JSON, six numbers each, equal to the
/// cluster objects of `fixtures/engine-text.json`, the offsets, lines and
/// flags exactly and the lengths read as `f32`, as `Math.fround` reads them;
/// the JSON's table is the fixture's without its clusters. Without the
/// table, no clusters come. With a piece in the bitmap face, its cells come
/// beside the JSON as bytes, equal to those the fixture lists, and the
/// JSON's pieces are the fixture's without them.
#[test]
fn the_table_clusters_cross_as_six_numbers_beside_the_json() {
    for (id, file) in FACES {
        put_face(id, file);
    }
    let recorded = json_file(FILE);
    let mut tables = 0;
    for call in recorded["calls"].as_array().unwrap() {
        let name = &call["name"];
        let measured = measure_text(&call["request"].to_string()).unwrap();
        let metrics: Value = serde_json::from_str(&measured.metrics).unwrap();
        let mut expected = call["result"].clone();
        assert_eq!(measured.cells, listed_cells(&mut expected), "{name}");
        let Some(Value::Array(objects)) = expected
            .get_mut("table")
            .and_then(|table| table.as_object_mut())
            .and_then(|table| table.remove("clusters"))
        else {
            assert_eq!(measured.clusters, None, "{name}");
            assert_eq!(metrics, expected, "{name}");
            continue;
        };
        tables += 1;
        assert!(metrics["table"].get("clusters").is_none(), "{name}");
        assert_eq!(metrics, expected, "{name}");
        let clusters = measured.clusters.unwrap();
        let (clusters, rest) = clusters.as_chunks::<TABLE_CLUSTER_STRIDE>();
        assert!(rest.is_empty(), "{name}");
        assert_eq!(clusters.len(), objects.len(), "{name}");
        assert!(!objects.is_empty(), "{name}");
        for (index, (numbers, object)) in clusters.iter().zip(&objects).enumerate() {
            for (member, &number) in CLUSTER_MEMBERS.iter().zip(numbers) {
                let listed = object[*member].as_f64().unwrap();
                let listed = match *member {
                    "x" | "advance" => f64::from(listed as f32),
                    _ => listed,
                };
                assert_eq!(number, listed, "{name}: cluster {index} {member}");
            }
        }
    }
    assert_eq!(tables, 5);
}

/// A story in the bitmap face, which story E4-11 lays out on whole dots
/// outside the text engine, gives its table's clusters beside the JSON as
/// six numbers each too: one a character of each line, each one cell wide,
/// tiling the line, a space flagged in a frame that wraps, and `layouts`
/// and `cached` 0. Its line feed ends a paragraph, as an outline story's
/// does (decision 21 of the E4 stories), and is no cluster.
#[test]
fn a_bitmap_story_s_table_clusters_cross_as_numbers_too() {
    let request = bitmap_table_request();
    let measured = measure_text(&request.to_string()).unwrap();
    let metrics: Value = serde_json::from_str(&measured.metrics).unwrap();
    let table = &metrics["table"];
    assert!(table.get("clusters").is_none(), "{metrics}");
    assert_eq!(
        (&table["layouts"], &table["cached"]),
        (&json!(0), &json!(0))
    );
    let lines = table["lines"].as_array().unwrap();
    let spans: Vec<(&Value, &Value, &Value)> = lines
        .iter()
        .map(|line| (&line["paragraph"], &line["start"], &line["end"]))
        .collect();
    assert_eq!(
        spans,
        [
            (&json!(0), &json!(0), &json!(1)),
            (&json!(1), &json!(2), &json!(6)),
            (&json!(1), &json!(7), &json!(9)),
        ],
        "{metrics}"
    );
    let clusters = measured.clusters.unwrap();
    let (clusters, rest) = clusters.as_chunks::<TABLE_CLUSTER_STRIDE>();
    assert!(rest.is_empty());
    let text: Vec<u16> = BITMAP_TEXT.encode_utf16().collect();
    let cell = clusters[0][4];
    assert!(cell > 0.0);
    let mut next = 0;
    for (index, row) in lines.iter().enumerate() {
        let mut start = row["start"].as_f64().unwrap();
        let mut x = 0.0;
        while start < row["end"].as_f64().unwrap() {
            let [from, to, line, left, advance, flags] = clusters[next];
            next += 1;
            assert_eq!((from, to, line), (start, start + 1.0, index as f64));
            assert_eq!((left, advance), (x, cell), "line {index}");
            let space = text[start as usize] == 0x20;
            assert_eq!(flags as u64 & 2 == 2, space, "line {index} at {start}");
            start = to;
            x = f64::from((left + advance) as f32);
        }
    }
    assert_eq!(next, clusters.len());
    // The line feed is no cluster.
    assert!(clusters.iter().all(|cluster| cluster[0] != 1.0));
}

/// Decision 19's amendment of E4-14: a piece in the bitmap face carries,
/// on the wire, its dot in micrometres, its scale, its cells' advance and
/// its slant in dots, its underline's thickness only when its run is
/// underlined, its x and its line's baseline in whole dots, and where its
/// cells are in the bytes beside the JSON (review of decision 19's change):
/// the index of its first cell and how many it has, each character's eight
/// rows, zeros for one outside ASCII; a piece in an outline face carries
/// none, and its result has no bytes.
#[test]
fn a_bitmap_piece_carries_its_cells_on_the_wire() {
    let request = bitmap_runs_request();
    let measured = measure_text(&request.to_string()).unwrap();
    assert!(measured.clusters.is_none());
    let bytes = measured.cells.expect("the cells");
    assert_eq!(bytes.len(), 11 * BITMAP_CELL_BYTES);
    assert!(!measured.metrics.contains("cells"));
    let metrics = measure(&request);
    let lines = metrics["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1, "{metrics}");
    let pieces = lines[0]["pieces"].as_array().unwrap();
    let ranges: Vec<(u64, u64)> = pieces
        .iter()
        .map(|piece| {
            (
                piece["start"].as_u64().unwrap(),
                piece["end"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(ranges, [(0, 4), (4, 7), (7, 8), (8, 11)]);
    // 3 mm at 203 dpi is 24 dots: scale 3, cells of 24 dots, on a baseline
    // 24 dots down; the spacing of 250 µm is 2 dots more. The rows are
    // font8x8's, in the bytes from cell `first` on.
    let bitmaps: Vec<&Value> = pieces.iter().map(|piece| &piece["bitmap"]).collect();
    assert_eq!(
        *bitmaps[0],
        json!({ "dot": 125.123, "scale": 3, "advance": 24, "slant": 0, "x": 0, "baseline": 24,
            "first": 0, "count": 4, "cells": [
            [99, 119, 127, 127, 107, 99, 99, 0], [0, 0, 51, 51, 51, 51, 110, 0],
            [0, 0, 110, 51, 51, 62, 48, 31], [0, 0, 0, 0, 0, 0, 0, 0],
        ] })
    );
    assert_eq!(&bytes[..8], [99, 119, 127, 127, 107, 99, 99, 0]);
    assert_eq!(
        (&bitmaps[1]["slant"], &bitmaps[1]["underline"]),
        (&json!(213), &json!(3))
    );
    assert_eq!(bitmaps[1]["cells"][0], json!([0, 0, 30, 51, 3, 51, 30, 0]));
    assert_eq!(pieces[2]["missing"], true);
    assert_eq!(bitmaps[2]["cells"], json!([[0, 0, 0, 0, 0, 0, 0, 0]]));
    assert_eq!(
        (&bitmaps[2]["slant"], &bitmaps[2]["underline"]),
        (&json!(213), &json!(3))
    );
    assert_eq!(bitmaps[3]["advance"], 26);
    assert!(bitmaps[3].get("underline").is_none());
    assert_eq!(
        bitmaps[3]["cells"][1],
        json!([12, 14, 12, 12, 12, 12, 63, 0])
    );
    // Each piece's x is whole dots, its cells' advance from the last, and
    // its cells follow the last piece's.
    let mut x = 0;
    let mut first = 0;
    for (piece, bitmap) in pieces.iter().zip(&bitmaps) {
        assert_eq!(bitmap["x"], x);
        assert_eq!(
            (piece["x"].as_f64().unwrap() * 203.0 / 25_400.0).round() as i64,
            x
        );
        assert_eq!(bitmap["baseline"], 24);
        assert_eq!(bitmap["first"], first);
        let count = bitmap["count"].as_i64().unwrap();
        x += bitmap["advance"].as_i64().unwrap() * count;
        first += count;
    }
    // An outline face's pieces carry no cells.
    let outline = json!({
        "frame": frame_value("no-wrap", 80_000, 10_000),
        "story": story_value("mug", json!({}), Value::Null),
        "fonts": [put_face("f400", "dejavu-sans-400.ttf")],
    });
    let measured = measure_text(&outline.to_string()).unwrap();
    assert!(measured.cells.is_none());
    assert!(!measured.metrics.contains("bitmap"));
}

/// The right-to-left (1) and missing (32) bits of a cluster's flags cross in
/// the array (review of decision 23's change): a Hebrew word the face
/// lacks, between two Latin ones, gives its clusters in visual order, right
/// to left, each right to left and missing, its first character, on the
/// right, starting a word.
#[test]
fn the_table_flags_right_to_left_and_missing_clusters() {
    let request = json!({
        "frame": frame_value("word-wrap", 30_000, 10_000),
        "story": story_value(RIGHT_TO_LEFT, json!({}), Value::Null),
        "fonts": [put_face("f400", "dejavu-sans-400.ttf")],
        "table": true,
    });
    let measured = measure_text(&request.to_string()).unwrap();
    let clusters = measured.clusters.unwrap();
    let (clusters, _) = clusters.as_chunks::<TABLE_CLUSTER_STRIDE>();
    let hebrew: Vec<(f64, f64)> = clusters
        .iter()
        .filter(|cluster| (4.0..8.0).contains(&cluster[0]))
        .map(|cluster| (cluster[0], cluster[5]))
        .collect();
    assert_eq!(hebrew, [(7.0, 33.0), (6.0, 33.0), (5.0, 33.0), (4.0, 37.0)]);
    assert!(
        clusters
            .iter()
            .filter(|cluster| !(4.0..8.0).contains(&cluster[0]))
            .all(|cluster| cluster[5] as u64 & 33 == 0)
    );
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
measureText returns for it natively, its metrics parsed: the 20 text frames of \
crates/mb-studio-render/fixtures/layout/frames/document.json under their ids, whose lines are \
the metrics of layouts.json there, then a character the face lacks, a soft hyphen in faces with \
U+2010, with U+002D alone and with neither, a justified paragraph, a story filled with a record \
and its derived columns, a shrink-to-fit frame at a fixed scale, a tab, which is a control piece, a \
ligature across two runs, and the editor's table (table: true) of a justified story of two \
paragraphs, twice: its table's layouts and cached count the paragraphs the call laid out and \
took from the engine's cache, so the first call lays both out and the second takes both from \
the cache, then the editor's table of a story in the bitmap face, which story E4-11 lays out on \
whole dots outside the text engine, so its layouts and cached are 0, and whose line feed is a \
cluster of its first line, then a story in the bitmap face with italic, underlined and spaced \
runs and a character outside ASCII, and the editor's table of a Hebrew word between two Latin \
ones in a face without Hebrew, whose clusters are flagged right to left and missing (1 and 32). \
Each piece in the bitmap face carries bitmap, what the canvas draws its cells with (decision 19 \
of the E4 stories): dot, the side of a dot in micrometres; scale; advance, the dots from one \
cell to the next; slant, in permille; underline, the rule's thickness in dots, only for an \
underlined run; x and baseline, the piece's x and its line's baseline in whole dots; and first \
and count, the index of its first cell in the result's cells and how many it has. A result's \
lengths are the layout's f32 micrometres, each written as the shortest decimal that reads back \
as it. measureText returns {metrics, clusters, cells} (decisions 19 and 23 of the E4 stories): \
metrics the JSON of TextMetrics, whose table holds no clusters and whose pieces hold no cells; \
only with table: true, clusters, one Float64Array of six numbers a cluster in the table's order \
(start, end, line, x, advance, flags); and only when a piece is in the bitmap face, cells, one \
Uint8Array of eight bytes a cell, the pieces' cells in the metrics' order, each cell's rows top \
first, the least significant bit leftmost, zeros for a character outside ASCII. A result here \
lists the clusters as objects in its table's clusters, so the offsets, lines and flags equal the \
array's numbers and Math.fround of each x and advance equals the array's number, and each \
piece's cells as its bitmap's cells, count arrays of eight numbers, equal to the bytes from cell \
first on. \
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
    calls.push((
        "a tab".to_owned(),
        json!({
            "frame": frame_value("no-wrap", 80_000, 10_000),
            "story": story_value("mug\tcup", json!({}), Value::Null),
            "fonts": [face("f400")],
        }),
    ));
    calls.push((
        "a ligature across two runs".to_owned(),
        json!({
            "frame": frame_value("no-wrap", 80_000, 10_000),
            "story": story_value(
                "fine",
                json!({}),
                json!([{ "text": "f" }, { "text": "ine", "color": "#ff0000" }]),
            ),
            "fonts": [face("f400")],
        }),
    ));
    let table = json!({
        "frame": frame_value("word-wrap", 30_000, 60_000),
        "story": story_value(
            "Glazed porcelain bowl, wheel\u{ad}thrown and fired.\nFine celadon glaze inside",
            json!({ "align": "justify" }),
            Value::Null,
        ),
        "fonts": [face("f400")],
        "table": true,
    });
    calls.push(("the editor's table".to_owned(), table.clone()));
    calls.push(("the editor's table again, from the cache".to_owned(), table));
    calls.push((
        "the editor's table of a story in the bitmap face".to_owned(),
        bitmap_table_request(),
    ));
    calls.push((
        "a story in the bitmap face with italic, underlined and spaced runs".to_owned(),
        bitmap_runs_request(),
    ));
    calls.push((
        "the editor's table of a story that mixes the bitmap face with an outline face".to_owned(),
        mixed_table_request(face("f400")),
    ));
    calls.push((
        "the editor's table of a right-to-left word the face lacks".to_owned(),
        json!({
            "frame": frame_value("word-wrap", 30_000, 10_000),
            "story": story_value(RIGHT_TO_LEFT, json!({}), Value::Null),
            "fonts": [face("f400")],
            "table": true,
        }),
    ));
    calls
}

/// A Hebrew word between two Latin ones, in a face without Hebrew: its
/// clusters are right to left (1) and missing (32).
const RIGHT_TO_LEFT: &str = "mug \u{5e9}\u{5dc}\u{5d5}\u{5dd} cup";

/// The bitmap face's font of the requests below.
fn bitmap_font() -> Value {
    json!({
        "id": "bitmap", "family": "Built-in 8x8", "weight": 400, "style": "normal",
        "source": { "builtin": "bitmap-8x8" },
    })
}

/// A request for a story with runs in the bitmap face, at 203 dpi, on one
/// line: `Mug ` upright, `caf\u{e9}` italic and underlined, its `\u{e9}`
/// outside ASCII, and ` 12` with a letter spacing of 250 µm, two dots.
fn bitmap_runs_request() -> Value {
    json!({
        "frame": frame_value("no-wrap", 60_000, 10_000),
        "story": story_value(
            "Mug caf\u{e9} 12",
            json!({ "font": "bitmap", "size": 3_000 }),
            json!([
                { "text": "Mug " },
                { "text": "caf\u{e9}", "italic": true, "underline": true },
                { "text": " 12", "letterSpacing": 250 },
            ]),
        ),
        "fonts": [bitmap_font()],
        "dpi": 203,
    })
}

/// The story of [`bitmap_table_request`].
const BITMAP_TEXT: &str = "A\nB CD EF";

/// A request for the editor's table of a story without runs in the bitmap
/// face, at 203 dpi, in a frame six cells wide that wraps: its line feed
/// ends its first paragraph, `A` (decision 21 of the E4 stories), and its
/// second wraps at the space before `EF`, which is in neither line, as
/// v5 wraps (story E4-11).
fn bitmap_table_request() -> Value {
    json!({
        "frame": frame_value("word-wrap", 6_000, 10_000),
        "story": story_value(BITMAP_TEXT, json!({ "font": "bitmap", "size": 1_000 }), Value::Null),
        "fonts": [bitmap_font()],
        "dpi": 203,
        "table": true,
    })
}

/// A request for the editor's table of a story that mixes the bitmap face
/// with an outline face (story E4-51), at 203 dpi, in a frame 24 mm wide
/// that wraps, a line a paragraph: `Mug, ` in the outline face `outline`,
/// `cup` italic in the bitmap face and ` tea`, then `EUR` and `12,50`
/// underlined in the bitmap face, which a word joiner keeps beside it.
fn mixed_table_request(outline: Value) -> Value {
    json!({
        "frame": frame_value("word-wrap", 24_000, 20_000),
        "story": story_value(
            "Mug, cup tea\nEUR12,50",
            json!({ "size": 3_000 }),
            json!([
                { "text": "Mug, " },
                { "text": "cup", "font": "bitmap", "italic": true },
                { "text": " tea\nEUR" },
                { "text": "12,50", "font": "bitmap", "underline": true },
            ]),
        ),
        "fonts": [outline, bitmap_font()],
        "dpi": 203,
        "table": true,
    })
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
