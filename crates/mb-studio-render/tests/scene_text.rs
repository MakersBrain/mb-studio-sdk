// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-12: the scene draws text frames. Each line a frame keeps (story
//! E4-10) becomes glyph runs, with the face's resource hash, the size and
//! each glyph's id and place in micrometres, and the text its clusters map
//! the glyphs to; in its run's colour, slanted where a run is italic in an
//! upright face, underlined from the face's `post` table, and clipped to the
//! frame's box in every overflow but `auto-height`.
//!
//! - The page of `fixtures/layout/frames/document.json`, the frames of every
//!   overflow mode and vertical alignment, builds the scene that
//!   `fixtures/scene/frames/` holds (`UPDATE_SCENES=1` writes it again),
//!   whose lines are the kept lines of `fixtures/layout/frames/layouts.json`
//!   placed in each frame (`fixtures/layout/README.md`, "Scene fixtures").
//! - The `text` golden's `embedded` frame and its stories that mix runs,
//!   with the `resources` golden's `shared-face` story, build glyph runs
//!   whose text, from the clusters, is the story's.
//! - A red run is red in an RGBA render and in a PDF that poppler renders.
//!   The writers are this test's own, drawing the glyph runs from their
//!   outlines (`scene::GlyphOutlines`); stories E4-18 (RGBA) and E4-23 (PDF)
//!   replace them with the backends.
//!
//! The faces are the subsets of DejaVu Sans in `fixtures/layout/fonts/`. The
//! crate archive, which cannot build `text-layout`, leaves this file and
//! `fixtures/scene/frames/` out.
#![cfg(all(feature = "model", feature = "v5", feature = "text-layout"))]

#[path = "support/corpus.rs"]
mod corpus;
#[allow(dead_code)]
mod pdf_support;
mod scene_support;

use std::cell::RefCell;

use mb_studio_render::layout::{LayoutError, LayoutErrorCode, TextEngine};
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{
    Clip, Colour, Geometry, GlyphOutlines, GlyphRun, Group, Item, PageScene, Paint, PathCommand,
    Point, Rect, SceneErrorCode, SceneOptions, Shape, Spot, SpotRole, Transform, build_page_by_id,
    build_page_partial_by_id,
};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::{Value, json};

use scene_support::{Named, check_set_with, fixture_text, fixture_with};

const LAYOUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout");

/// DejaVu Sans Book and Bold, the faces of the frames fixture.
const FACES: [&str; 2] = ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"];

/// The bytes of a face of `fixtures/layout/fonts/`.
fn face(file: &str) -> Vec<u8> {
    std::fs::read(format!("{LAYOUT}/fonts/{file}")).expect("a face")
}

/// A store holding DejaVu Sans Book and Bold, and their SHA-256s.
fn dejavu() -> (ResourceStore, [String; 2]) {
    let mut store = ResourceStore::new();
    let hashes = FACES.map(|file| {
        let bytes = face(file);
        let sha256 = sha256_hex(&bytes);
        store
            .put(&sha256, "font/ttf", bytes)
            .expect("the store takes the face");
        sha256
    });
    (store, hashes)
}

/// A package's document, validated.
fn package(value: Value) -> StudioDocument {
    validate_value(value, Container::Package, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// The frames fixture's document: a package, whose faces are in the store.
fn frames_document() -> StudioDocument {
    let text = std::fs::read_to_string(format!("{LAYOUT}/frames/document.json")).unwrap();
    package(serde_json::from_str(&text).unwrap())
}

/// A package of one page `p`, 120 by 80 mm, output through `o` (a PDF
/// profile without a dpi), with `elements` and `stories`, in the fonts
/// `f400` and `f700` (DejaVu Sans Book and Bold, `normal`) and `f400i`
/// (the Book face's bytes as a document italic face), and the swatches
/// `sw-red` and `sw-cut`, a spot.
fn document(hashes: &[String; 2], stories: Value, elements: Value) -> StudioDocument {
    package(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "scene-text",
        "title": "Text in the scene (story E4-12)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": [{"id": "p", "size": {"width": 120000, "height": 80000}, "elements": elements}],
        "stories": stories,
        "fonts": [
            {"id": "f400", "family": "DejaVu Sans", "weight": 400, "style": "normal",
             "source": {"resource": hashes[0]}},
            {"id": "f700", "family": "DejaVu Sans", "weight": 700, "style": "normal",
             "source": {"resource": hashes[1]}},
            {"id": "f400i", "family": "DejaVu Sans", "weight": 400, "style": "italic",
             "source": {"resource": hashes[0]}},
        ],
        "swatches": [
            {"id": "sw-red", "name": "Red", "color": "#FF0000"},
            {"id": "sw-cut", "name": "Cut", "color": "#FF00FF",
             "spot": {"name": "CutContour", "role": "cut"}},
        ],
        "resources": [
            {"sha256": hashes[0], "name": FACES[0], "mediaType": "font/ttf",
             "byteLength": face(FACES[0]).len()},
            {"sha256": hashes[1], "name": FACES[1], "mediaType": "font/ttf",
             "byteLength": face(FACES[1]).len()},
        ],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    }))
}

/// A text frame `id` of the story `story`, at `x`, `y`, `width` by `height`
/// micrometres.
fn frame(id: &str, story: &str, overflow: &str, [x, y, width, height]: [u64; 4]) -> Value {
    json!({
        "id": id, "type": "text", "story": story, "overflow": overflow,
        "transform": {"x": x, "y": y, "width": width, "height": height},
    })
}

/// The scene of page `p` through `o`, its faces from `store`.
fn scene(document: &StudioDocument, store: &ResourceStore) -> PageScene {
    let options = SceneOptions {
        store: Some(store),
        ..SceneOptions::default()
    };
    build_page_by_id(document, "p", "o", &options).unwrap_or_else(|error| panic!("{error}"))
}

/// The groups at the top of a scene, one per element.
fn groups(scene: &PageScene) -> Vec<&Group> {
    scene
        .items
        .iter()
        .map(|item| match item {
            Item::Group(group) => group,
            other => panic!("not an element's group: {other:?}"),
        })
        .collect()
}

/// The glyph runs of a group, in order.
fn runs(group: &Group) -> Vec<&GlyphRun> {
    group
        .items
        .iter()
        .filter_map(|item| match item {
            Item::GlyphRun(run) => Some(run),
            _ => None,
        })
        .collect()
}

/// The text of a group's glyph runs, run after run.
fn drawn_text(group: &Group) -> String {
    runs(group).iter().map(|run| run.text.as_str()).collect()
}

/// Each glyph's cluster is the byte offset of a character of its run's
/// text, and the clusters of a left-to-right run never go back.
fn assert_clusters_index_the_text(run: &GlyphRun) {
    let mut last = 0;
    for glyph in &run.glyphs {
        let cluster = glyph.cluster as usize;
        assert!(
            cluster < run.text.len() && run.text.is_char_boundary(cluster),
            "cluster {cluster} of {:?}",
            run.text
        );
        assert!(cluster >= last, "clusters go back in {:?}", run.text);
        last = cluster;
    }
}

#[test]
fn the_frames_fixture_builds_its_fixture_scene() {
    let (store, _) = dejavu();
    let named = Named {
        name: "document".to_owned(),
        document: frames_document(),
    };
    let options = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    check_set_with("frames", &[named], &options);
}

/// Each frame of the frames fixture draws the kept lines of `layouts.json`:
/// each glyph run of a line on its baseline, at the frame's corner plus the
/// content box's offset and the line's baseline below the content box's top,
/// the line's first glyph at its `x`; the frame is clipped to its box where
/// `clipped` is true, and an `auto-height` frame, not clipped, draws its
/// lines `frameHeight` tall, below its box.
#[test]
fn each_frame_draws_the_kept_lines_of_its_layout() {
    let (store, _) = dejavu();
    let document = frames_document();
    let scene = scene_of(&document, &store, "p1", "o-pdf");
    let layouts: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(format!("{LAYOUT}/frames/layouts.json")).unwrap(),
    )
    .unwrap();
    let elements: Vec<Value> = document.pages[0]
        .elements
        .iter()
        .map(|element| serde_json::to_value(element).unwrap())
        .collect();
    let groups = groups(&scene);
    assert_eq!(groups.len(), layouts.len());
    for ((group, layout), element) in groups.iter().zip(&layouts).zip(&elements) {
        let name = layout["frame"].as_str().unwrap();
        assert_eq!(element["id"], name);
        let at = |key: &str| element["transform"][key].as_f64().unwrap();
        let bounds = Rect {
            x: at("x"),
            y: at("y"),
            width: at("width"),
            height: at("height"),
        };
        let clipped = layout["clipped"].as_bool().unwrap();
        assert_eq!(group.clip, clipped.then_some(Clip::Rect(bounds)), "{name}");
        let content = |index: usize| layout["content"][index].as_f64().unwrap();
        let kept: Vec<&Value> = layout["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|line| line["kept"] == true)
            .collect();
        assert_eq!(
            kept.len() as u64,
            layout["kept"].as_u64().unwrap(),
            "{name}"
        );
        // The runs of one line share its baseline, and lines go down.
        let mut lines: Vec<(f64, f64)> = Vec::new();
        for run in runs(group) {
            let first = run.glyphs.first().expect("a glyph");
            assert!(run.glyphs.iter().all(|glyph| glyph.y == first.y), "{name}");
            match lines.last() {
                Some((y, _)) if *y == first.y => {}
                _ => lines.push((first.y, first.x)),
            }
        }
        assert_eq!(lines.len(), kept.len(), "{name}");
        for ((y, x), line) in lines.iter().zip(&kept) {
            let baseline = bounds.y + content(1) + line["baseline"].as_f64().unwrap();
            let left = bounds.x + content(0) + line["x"].as_f64().unwrap();
            assert!(
                (y - baseline).abs() < 0.01,
                "{name}: {y} against {baseline}"
            );
            assert!((x - left).abs() < 0.01, "{name}: {x} against {left}");
        }
        if layout["overflow"] == "auto-height" {
            let frame_height = layout["frameHeight"].as_f64().unwrap();
            assert!(frame_height > bounds.height, "{name}");
            let last = lines.last().unwrap().0;
            assert!(
                last > bounds.y + bounds.height,
                "{name} draws below its box"
            );
        }
    }
}

/// The scene of `page` through `profile`, its faces from `store`.
fn scene_of(
    document: &StudioDocument,
    store: &ResourceStore,
    page: &str,
    profile: &str,
) -> PageScene {
    let options = SceneOptions {
        store: Some(store),
        ..SceneOptions::default()
    };
    build_page_by_id(document, page, profile, &options).unwrap_or_else(|error| panic!("{error}"))
}

/// The golden `name` of the corpus.
fn golden(name: &str) -> Value {
    let path = corpus::goldens().join(format!("{name}.mbs.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// The group of the element `id` of the first page, with the story it
/// shows, built partially from `value`.
fn golden_frame(value: &Value, id: &str) -> (Group, String, Vec<(usize, &'static str)>) {
    let document = validate_value(value.clone(), Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"));
    let (scene, pending) =
        build_page_partial_by_id(&document, "page-1", "thermal", &SceneOptions::default())
            .unwrap_or_else(|error| panic!("{error}"));
    let elements = value["pages"][0]["elements"].as_array().unwrap();
    let index = elements
        .iter()
        .position(|element| element["id"] == id)
        .unwrap();
    let story = elements[index]["story"].as_str().unwrap();
    let text = value["stories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["id"] == story)
        .unwrap()["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let group = groups(&scene)
        .into_iter()
        .find(|group| group.element == Some(index))
        .unwrap()
        .clone();
    let pending = pending
        .iter()
        .map(|error| (error.element.unwrap(), error.code.as_str()))
        .collect();
    (group, text, pending)
}

/// What a group draws, item by item, as text: a glyph run's text, and the
/// characters of a [`BitmapText`](mb_studio_render::scene::BitmapText)'s
/// cells, read back from their bits, which leave the spaces out; with
/// each glyph run's size, colour and slant, or each cell item's scale,
/// colour and slant.
fn drawn_items(group: &Group) -> Vec<(String, f64, String, u16)> {
    let glyph = |rows: [u8; 8]| {
        (b'!'..=b'~')
            .map(char::from)
            .find(|character| {
                font8x8::UnicodeFonts::get(&font8x8::BASIC_FONTS, *character) == Some(rows)
            })
            .expect("an ASCII glyph")
    };
    group
        .items
        .iter()
        .filter_map(|item| match item {
            Item::GlyphRun(run) => Some((run.text.clone(), run.size, run.colour.hex(), run.slant)),
            Item::BitmapText(text) => Some((
                text.cells.iter().map(|cell| glyph(cell.rows)).collect(),
                f64::from(text.scale),
                text.colour.hex(),
                text.slant,
            )),
            _ => None,
        })
        .collect()
}

/// Acceptance criterion 1 of story E4-12, and the first of story E4-51:
/// the `text` golden's runs (`font-demo`, `font-demo-italic`) and the
/// `resources` golden's `shared-face` story build glyph runs whose text,
/// from the clusters, is the story's.
///
/// The `embedded` frame is all in `font-demo`. The stories `runs` and
/// `runs-shared-face` of `text`, and `shared-face` of `resources`, mix the
/// outline face with runs in the bitmap face (decision 19 of the E4
/// stories), which story E4-51 lays out: they build without a pending
/// entry, their glyph runs and the cells of their runs in the bitmap face
/// giving back the story's text in order, its spaces aside, which light no
/// dot.
#[test]
fn the_text_and_resources_goldens_build_glyph_runs_whose_text_is_the_story_s() {
    let text = golden("text");
    let (group, story, pending) = golden_frame(&text, "embedded");
    assert!(pending.is_empty(), "{pending:?}");
    assert_eq!(drawn_text(&group), story);
    assert_eq!(story, "AAA AA");
    runs(&group)
        .iter()
        .for_each(|run| assert_clusters_index_the_text(run));
    let resources = golden("resources");
    for (value, id) in [
        (&text, "runs"),
        (&text, "runs-shared-face"),
        (&resources, "shared-face"),
    ] {
        let (group, story, pending) = golden_frame(value, id);
        assert!(pending.is_empty(), "{id}: {pending:?}");
        let drawn: String = drawn_items(&group)
            .into_iter()
            .map(|(text, ..)| text)
            .collect();
        assert_eq!(drawn.replace(' ', ""), story.replace(' ', ""), "{id}");
        runs(&group)
            .iter()
            .for_each(|run| assert_clusters_index_the_text(run));
    }
    // `runs`: `AA` in #333333 at 6 mm, ` plain ` in the bitmap face at the
    // defaults' 4 mm, 32 dots at 203 dpi, a scale of 4, and `AA` in the
    // document italic face, italic, underlined, so not slanted.
    let (group, _, _) = golden_frame(&text, "runs");
    assert_eq!(
        drawn_items(&group),
        [
            ("AA".to_owned(), 6000.0, "#333333".to_owned(), 0),
            ("plain".to_owned(), 4.0, "#000000".to_owned(), 0),
            ("AA".to_owned(), 4000.0, "#000000".to_owned(), 0),
        ]
    );
    let runs: Vec<&str> = runs(&group).iter().map(|run| run.text.as_str()).collect();
    assert_eq!(runs, ["AA", "AA"]);
    // Its underline comes just before the run it underlines.
    let last = group.items.len() - 1;
    assert!(matches!(group.items[last], Item::GlyphRun(_)));
    assert!(matches!(group.items[last - 1], Item::Shape(_)));
    let (group, story, _) = golden_frame(&resources, "shared-face");
    assert_eq!(story, "AA, AA");
    assert_eq!(drawn_text(&group), "AAAA");
}

/// A run's colour is its swatch's, the swatch's spot kept, or its literal
/// colour, its alpha kept, else the defaults', else black; every item of
/// the frame carries the element's alpha.
#[test]
fn a_run_takes_its_colour_and_the_element_s_alpha() {
    let (store, hashes) = dejavu();
    let stories = json!([{
        "id": "s", "defaults": {"font": "f400", "size": 5000, "color": {"swatch": "sw-cut"}},
        "text": "Cut red green black",
        "runs": [
            {"text": "Cut "},
            {"text": "red ", "color": {"swatch": "sw-red"}},
            {"text": "green ", "color": "#00800080"},
            {"text": "black"},
        ],
    }, {
        "id": "t", "defaults": {"font": "f400", "size": 5000}, "text": "black",
    }]);
    let mut elements = json!([
        frame("one", "s", "no-wrap", [5000, 5000, 110000, 10000]),
        frame("two", "t", "no-wrap", [5000, 20000, 110000, 10000]),
    ]);
    elements[0]["opacity"] = json!(500);
    let scene = scene(&document(&hashes, stories, elements), &store);
    let groups = groups(&scene);
    let colours: Vec<(&str, Colour, u16)> = runs(groups[0])
        .iter()
        .map(|run| (run.text.as_str(), run.colour.clone(), run.alpha))
        .collect();
    let cut = Colour {
        rgba: [255, 0, 255, 255],
        spot: Some(Box::new(Spot {
            swatch: "sw-cut".to_owned(),
            name: "CutContour".to_owned(),
            role: SpotRole::Cut,
        })),
    };
    let plain = |rgba| Colour { rgba, spot: None };
    assert_eq!(
        colours,
        [
            ("Cut ", cut.clone(), 500),
            ("red ", plain([255, 0, 0, 255]), 500),
            ("green ", plain([0, 128, 0, 128]), 500),
            ("black", cut, 500),
        ]
    );
    let black = runs(groups[1]);
    assert_eq!(black.len(), 1);
    assert_eq!(black[0].colour, plain([0, 0, 0, 255]));
    assert_eq!(black[0].alpha, 1000);
}

/// The underline of a face: its `post` table's `underlinePosition` and
/// `underlineThickness`, over its `head` table's `unitsPerEm`.
fn post_underline(bytes: &[u8]) -> (f64, f64) {
    let be16 = |at: usize| i16::from_be_bytes([bytes[at], bytes[at + 1]]);
    let be32 = |at: usize| {
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
    };
    let tables = be16(4) as usize;
    let table = |tag: &[u8]| {
        (0..tables)
            .map(|index| 12 + 16 * index)
            .find(|record| &bytes[*record..record + 4] == tag)
            .map(|record| be32(record + 8))
            .unwrap()
    };
    let units = f64::from(be16(table(b"head") + 18));
    let post = table(b"post");
    (
        f64::from(be16(post + 8)) / units,
        f64::from(be16(post + 10)) / units,
    )
}

/// A run set italic in a face whose `style` is `normal` is slanted by
/// 213/1000; one in a document italic face is drawn as it is. An underlined
/// run is preceded by its rule: a rectangle in its colour from the face's
/// `post` table, as v5 draws it, across the run's clusters; at least a dot
/// thick in a scene with a dpi.
#[test]
fn italic_runs_slant_in_upright_faces_and_underlines_come_from_the_post_table() {
    let (store, hashes) = dejavu();
    let stories = json!([{
        "id": "s", "defaults": {"font": "f400", "size": 5000},
        "text": "Up slant face under",
        "runs": [
            {"text": "Up "},
            {"text": "slant ", "italic": true},
            {"text": "face ", "font": "f400i", "italic": true},
            {"text": "under", "underline": true, "color": {"swatch": "sw-red"}},
        ],
    }]);
    let elements = json!([frame("one", "s", "no-wrap", [5000, 5000, 110000, 10000])]);
    let document = document(&hashes, stories.clone(), elements.clone());
    let scene = scene(&document, &store);
    let group = groups(&scene)[0];
    let slants: Vec<(&str, u16)> = runs(group)
        .iter()
        .map(|run| (run.text.as_str(), run.slant))
        .collect();
    assert_eq!(
        slants,
        [("Up ", 0), ("slant ", 213), ("face ", 0), ("under", 0)]
    );
    let [.., Item::Shape(rule), Item::GlyphRun(under)] = group.items.as_slice() else {
        panic!("the underline comes before its run: {:?}", group.items);
    };
    let (position, thickness) = post_underline(&face(FACES[0]));
    let baseline = under.glyphs[0].y;
    assert_eq!(rule.geometry, Geometry::Rect { radius: 0.0 });
    assert_eq!(
        rule.fill,
        Some(Paint::Solid {
            colour: under.colour.clone()
        })
    );
    assert_eq!(rule.stroke, None);
    assert!((rule.bounds.y - (baseline - position * 5000.0)).abs() < 0.001);
    assert!((rule.bounds.height - thickness * 5000.0).abs() < 0.001);
    assert_eq!(rule.bounds.x, under.glyphs[0].x);
    let last = under.glyphs.last().unwrap();
    assert!(rule.bounds.x + rule.bounds.width > last.x);

    // At 72 dpi a dot is 352.8 µm, thicker than DejaVu's rule at 5 mm.
    let options = SceneOptions {
        store: Some(&store),
        dpi: Some(72),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&document, "p", "o", &options).unwrap();
    let [.., Item::Shape(rule), Item::GlyphRun(_)] = groups(&scene)[0].items.as_slice() else {
        panic!("no underline");
    };
    assert!(thickness * 5000.0 < 25_400.0 / 72.0);
    assert!((rule.bounds.height - 25_400.0 / 72.0).abs() < 0.001);
}

/// The rule of each underlined run of `group`, with the run it underlines.
fn underlined(group: &Group) -> Vec<(&Shape, &GlyphRun)> {
    group
        .items
        .windows(2)
        .filter_map(|pair| match pair {
            [Item::Shape(rule), Item::GlyphRun(run)] => Some((rule, run)),
            _ => None,
        })
        .collect()
}

/// A face without a `post` table, the corpus's demo face, underlines a
/// tenth of the em below the baseline, a twentieth of the em thick; one
/// whose `post` table gives a thickness of 0 or less keeps its position and
/// is a twentieth of the em thick, as v5 draws them (`v5/render.rs`,
/// `draw_embedded_line`).
#[test]
fn an_underline_falls_back_without_a_post_table_or_its_thickness() {
    // The `text` golden's `embedded` frame, all in the demo face at 5 mm,
    // underlined, at the thermal profile's 203 dpi, where a dot is 125 µm.
    let mut text = golden("text");
    let story = text["stories"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|story| story["id"] == "embedded")
        .unwrap();
    story["defaults"]["underline"] = json!(true);
    let (group, story, pending) = golden_frame(&text, "embedded");
    assert!(
        pending
            .iter()
            .all(|(element, _)| group.element != Some(*element))
    );
    let [(rule, run)] = underlined(&group)[..] else {
        panic!("one underlined run: {:?}", group.items);
    };
    assert_eq!(run.text, story);
    assert!((rule.bounds.y - (run.glyphs[0].y + 500.0)).abs() < 0.002);
    assert!((rule.bounds.height - 250.0).abs() < 0.002);

    // DejaVu Sans Book with a `post` thickness of 0, then -1.
    let book = face(FACES[0]);
    let (position, _) = post_underline(&book);
    let post = {
        let tables = usize::from(u16::from_be_bytes([book[4], book[5]]));
        let record = (0..tables)
            .map(|index| 12 + 16 * index)
            .find(|record| &book[*record..record + 4] == b"post")
            .unwrap();
        u32::from_be_bytes(book[record + 8..record + 12].try_into().unwrap()) as usize
    };
    for thickness in [0i16, -1] {
        let mut patched = book.clone();
        patched[post + 10..post + 12].copy_from_slice(&thickness.to_be_bytes());
        let (mut store, mut hashes) = dejavu();
        hashes[0] = sha256_hex(&patched);
        store.put(&hashes[0], "font/ttf", patched).unwrap();
        let stories = json!([{
            "id": "s", "defaults": {"font": "f400", "size": 5000, "underline": true},
            "text": "under",
        }]);
        let elements = json!([frame("one", "s", "no-wrap", [5000, 5000, 110000, 10000])]);
        let scene = scene(&document(&hashes, stories, elements), &store);
        let [(rule, run)] = underlined(groups(&scene)[0])[..] else {
            panic!("one underlined run");
        };
        assert!((rule.bounds.y - (run.glyphs[0].y - position * 5000.0)).abs() < 0.002);
        assert!((rule.bounds.height - 250.0).abs() < 0.002, "{thickness}");
    }
}

/// An underline stops at its line's width: the spaces a line ends with
/// where it wraps are not underlined, as the canvas leaves them, but the
/// spaces that end a paragraph are, as they are in its last line's width.
#[test]
fn an_underline_stops_at_the_line_s_width() {
    let (store, hashes) = dejavu();
    let stories = json!([{
        "id": "s", "defaults": {"font": "f400", "size": 5000, "underline": true},
        "text": "under line   ends here  ",
    }]);
    let elements = json!([frame("one", "s", "word-wrap", [5000, 5000, 30000, 30000])]);
    let scene = scene(&document(&hashes, stories, elements), &store);
    let lines = underlined(groups(&scene)[0]);
    let [(first, wrapped), (last, ending)] = lines[..] else {
        panic!("two underlined lines: {lines:?}");
    };
    // The x of each space a run ends with.
    let trailing = |run: &GlyphRun| -> Vec<f64> {
        let spaces = run
            .glyphs
            .iter()
            .rev()
            .take_while(|glyph| run.text[glyph.cluster as usize..].starts_with(' '));
        let mut xs: Vec<f64> = spaces.map(|glyph| glyph.x).collect();
        xs.reverse();
        xs
    };
    // "under line   " wraps after its three spaces, which hang past the
    // line's width: the rule stops where the first of them starts.
    assert_eq!(wrapped.text, "under line   ");
    let spaces = trailing(wrapped);
    assert_eq!(spaces.len(), 3);
    assert_eq!(first.bounds.x, wrapped.glyphs[0].x);
    assert!((first.bounds.x + first.bounds.width - spaces[0]).abs() < 0.002);
    // "ends here  " ends the paragraph: the rule runs on under both spaces,
    // to the end of the last.
    assert_eq!(ending.text, "ends here  ");
    let spaces = trailing(ending);
    let advance = spaces[1] - spaces[0];
    assert!(advance > 1000.0);
    assert!((last.bounds.x + last.bounds.width - (spaces[1] + advance)).abs() < 0.005);
}

/// Every overflow but `auto-height` clips its frame to its box. An
/// `auto-height` frame keeps every line, drawn below its box when its story
/// is taller than the box, and is turned about the centre of its box as the
/// document gives it, as the canvas turns it.
#[test]
fn frames_clip_but_auto_height_which_turns_about_its_box_s_centre() {
    let (store, hashes) = dejavu();
    let text = "Speckled stoneware mug, wheel thrown and fired to cone 6 with a matte white glaze.";
    let modes = [
        "no-wrap",
        "word-wrap",
        "clip",
        "shrink-to-fit",
        "auto-height",
    ];
    // One story per frame, as rule 4 of the schema asks.
    let stories: Vec<Value> = (0..modes.len())
        .map(|index| {
            json!({"id": format!("s{index}"), "defaults": {"font": "f400", "size": 4000},
                   "text": text})
        })
        .collect();
    let mut elements: Vec<Value> = modes
        .iter()
        .enumerate()
        .map(|(index, mode)| {
            frame(
                &format!("f{index}"),
                &format!("s{index}"),
                mode,
                [5000, 5000 + 15_000 * index as u64, 50_000, 6_000],
            )
        })
        .collect();
    elements[4]["transform"]["rotation"] = json!(90_000);
    let scene = scene(&document(&hashes, json!(stories), json!(elements)), &store);
    let groups = groups(&scene);
    for (group, mode) in groups.iter().zip(modes) {
        let element = group.element.unwrap();
        let bounds = Rect {
            x: 5000.0,
            y: 5000.0 + 15_000.0 * element as f64,
            width: 50_000.0,
            height: 6_000.0,
        };
        let clip = (mode != "auto-height").then_some(Clip::Rect(bounds));
        assert_eq!(group.clip, clip, "{mode}");
        if mode == "auto-height" {
            assert_eq!(
                group.transform,
                Some(Transform::Rotate {
                    millidegrees: 90_000,
                    centre: bounds.centre(),
                })
            );
            assert_eq!(drawn_text(group), text);
            let lowest = runs(group)
                .iter()
                .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.y))
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(lowest > bounds.y + bounds.height);
        }
    }
}

/// A frame with an inset lays its lines out in its content box and clips
/// them at its box, the inset included, as a frame in the bitmap face is
/// clipped (decision 22 of the E4 stories).
#[test]
fn an_inset_frame_clips_at_its_box() {
    let (store, hashes) = dejavu();
    let stories = json!([{"id": "s", "defaults": {"font": "f400", "size": 4000}, "text": "Inset"}]);
    let mut element = frame("f", "s", "clip", [5000, 5000, 50_000, 10_000]);
    element["inset"] = json!(2000);
    let scene = scene(&document(&hashes, stories, json!([element])), &store);
    let group = groups(&scene)[0];
    assert_eq!(
        group.clip,
        Some(Clip::Rect(Rect {
            x: 5000.0,
            y: 5000.0,
            width: 50_000.0,
            height: 10_000.0,
        }))
    );
    let first = runs(group)[0].glyphs[0].x;
    assert!((first - 7000.0).abs() < 0.01, "{first}");
}

/// A control character, such as a tab, draws nothing where the face would
/// draw its `.notdef`, as the canvas draws none; its text stays in the run.
#[test]
fn a_tab_draws_no_glyph_and_keeps_its_text() {
    let (store, hashes) = dejavu();
    let stories = json!([{"id": "s", "defaults": {"font": "f400", "size": 4000}, "text": "a\tb"}]);
    let elements = json!([frame("one", "s", "no-wrap", [5000, 5000, 50000, 10000])]);
    let scene = scene(&document(&hashes, stories, elements), &store);
    let runs = runs(groups(&scene)[0]);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].text, "a\tb");
    let clusters: Vec<u32> = runs[0].glyphs.iter().map(|glyph| glyph.cluster).collect();
    assert_eq!(clusters, [0, 2]);
    assert!(runs[0].glyphs.iter().all(|glyph| glyph.id != 0));
}

/// A frame whose story names no story is a reference that names nothing; a
/// face whose bytes are neither in the store nor in the document is the
/// layout's `resource.missing` on that font, which refuses the page, partial
/// or not.
#[test]
fn a_missing_story_or_face_refuses_the_page() {
    let (store, hashes) = dejavu();
    let stories = json!([{"id": "s", "defaults": {"font": "f700", "size": 4000}, "text": "Mug"}]);
    let elements = json!([frame("one", "s", "no-wrap", [5000, 5000, 50000, 10000])]);
    let document = document(&hashes, stories, elements);
    let error = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap_err();
    assert_eq!(
        error.code,
        SceneErrorCode::Layout(LayoutError {
            code: LayoutErrorCode::ResourceMissing,
            font: Some(1),
            run: None,
        })
    );
    assert_eq!(error.code.as_str(), "resource.missing");
    assert!(!error.code.is_pending());
    assert_eq!(error.element, Some(0));
    let partial = build_page_partial_by_id(&document, "p", "o", &SceneOptions::default());
    assert_eq!(partial.unwrap_err(), error);

    let mut value = serde_json::to_value(&document).unwrap();
    value["pages"][0]["elements"][0]["story"] = json!("nothing");
    let unvalidated: StudioDocument = serde_json::from_value(value).unwrap();
    let options = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    let error = build_page_by_id(&unvalidated, "p", "o", &options).unwrap_err();
    assert_eq!(error.code, SceneErrorCode::Reference);
    assert_eq!(error.element, Some(0));
}

/// An engine the caller gives keeps its faces and its paragraph cache from
/// one scene to the next; one that is borrowed while the scene is built is
/// passed over for the scene's own, which draws the same scene.
#[test]
fn a_shared_engine_serves_the_next_scene() {
    let (store, _) = dejavu();
    let document = frames_document();
    let engine = RefCell::new(TextEngine::new());
    let options = SceneOptions {
        store: Some(&store),
        text: Some(&engine),
        ..SceneOptions::default()
    };
    let first = build_page_by_id(&document, "p1", "o-pdf", &options).unwrap();
    let laid = engine.borrow().counters();
    assert!(laid.layouts > 0);
    let second = build_page_by_id(&document, "p1", "o-pdf", &options).unwrap();
    assert_eq!(second, first);
    let again = engine.borrow().counters();
    assert_eq!(again.layouts, laid.layouts, "laid out again");
    assert!(again.hits > laid.hits);
    let borrowed = engine.borrow_mut();
    let third = build_page_by_id(&document, "p1", "o-pdf", &options).unwrap();
    drop(borrowed);
    assert_eq!(third.to_json(), first.to_json());
    // Two runs give the same bytes, with the shared engine or without.
    let named = Named {
        name: "document".to_owned(),
        document,
    };
    let own = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    assert_eq!(
        fixture_text(&fixture_with(&named, &options)),
        fixture_text(&fixture_with(&named, &own))
    );
}

/// The points of a path.
fn points(path: &[PathCommand]) -> Vec<Point> {
    path.iter()
        .flat_map(|command| match command {
            PathCommand::MoveTo(to) | PathCommand::LineTo(to) => vec![*to],
            PathCommand::QuadTo(control, to) => vec![*control, *to],
            PathCommand::CubicTo(first, second, to) => vec![*first, *second, *to],
            PathCommand::Close => Vec::new(),
        })
        .collect()
}

/// `GlyphOutlines` draws a glyph from its face at the run's size, y down
/// from its baseline, each run's glyph at its place, and slants a run's
/// points by 213/1000 of their height above its baseline.
#[test]
fn glyph_outlines_place_scale_and_slant_each_glyph() {
    assert!(GlyphOutlines::new(b"not a face").is_none());
    let (store, hashes) = dejavu();
    let stories = json!([{
        "id": "s", "defaults": {"font": "f700", "size": 10000}, "text": "HH",
        "runs": [{"text": "H"}, {"text": "H", "italic": true}],
    }]);
    let elements = json!([frame("one", "s", "no-wrap", [5000, 5000, 50000, 20000])]);
    let scene = scene(&document(&hashes, stories, elements), &store);
    let runs = runs(groups(&scene)[0]);
    let outlines = GlyphOutlines::new(&face(FACES[1])).unwrap();
    let upright = runs[0];
    let glyph = upright.glyphs[0];
    let alone = points(&outlines.glyph(glyph.id, upright.size));
    assert!(!alone.is_empty());
    // An H of DejaVu Sans Bold stands on the baseline, 0.729 em tall.
    let top = alone
        .iter()
        .map(|point| point.y)
        .fold(f64::INFINITY, f64::min);
    let bottom = alone
        .iter()
        .map(|point| point.y)
        .fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(bottom, 0.0);
    assert!((top + 7290.0).abs() < 1.0, "{top}");
    let placed = points(&outlines.run(upright));
    assert_eq!(placed.len(), alone.len());
    for (placed, alone) in placed.iter().zip(&alone) {
        assert!((placed.x - (alone.x + glyph.x)).abs() < 0.002);
        assert!((placed.y - (alone.y + glyph.y)).abs() < 0.002);
    }
    let slanted = runs[1];
    assert_eq!(slanted.slant, 213);
    let glyph = slanted.glyphs[0];
    for (point, alone) in points(&outlines.run(slanted)).iter().zip(&alone) {
        let lift = -alone.y;
        assert!((point.x - (alone.x + glyph.x + lift * 0.213)).abs() < 0.002);
        assert!((point.y - (alone.y + glyph.y)).abs() < 0.002);
    }
}

/// An RGBA render of a scene's text, for this test only (story E4-18 draws
/// scenes in RGBA): white, each frame's underlines and glyph runs filled
/// anti-aliased at `scale` pixels per micrometre, their colour's alpha and
/// their item's alpha ignored, clips and rotations too.
fn render_rgba(scene: &PageScene, engine: &TextEngine, scale: f32) -> resvg::tiny_skia::Pixmap {
    use resvg::tiny_skia::{
        Color, FillRule, Paint as SkPaint, PathBuilder, Pixmap, Rect as SkRect,
        Transform as SkTransform,
    };
    let width = (scene.size.width as f32 * scale).ceil() as u32;
    let height = (scene.size.height as f32 * scale).ceil() as u32;
    let mut pixmap = Pixmap::new(width, height).unwrap();
    pixmap.fill(Color::WHITE);
    let transform = SkTransform::from_scale(scale, scale);
    let paint = |colour: &Colour| {
        let mut paint = SkPaint::default();
        let [red, green, blue, _] = colour.rgba;
        paint.set_color_rgba8(red, green, blue, 255);
        paint.anti_alias = true;
        paint
    };
    for item in groups(scene).into_iter().flat_map(|group| &group.items) {
        match item {
            Item::GlyphRun(run) => {
                let outlines = GlyphOutlines::new(engine.face_data(&run.font).unwrap()).unwrap();
                let mut builder = PathBuilder::new();
                for command in outlines.run(run) {
                    match command {
                        PathCommand::MoveTo(to) => builder.move_to(to.x as f32, to.y as f32),
                        PathCommand::LineTo(to) => builder.line_to(to.x as f32, to.y as f32),
                        PathCommand::QuadTo(control, to) => builder.quad_to(
                            control.x as f32,
                            control.y as f32,
                            to.x as f32,
                            to.y as f32,
                        ),
                        PathCommand::CubicTo(first, second, to) => builder.cubic_to(
                            first.x as f32,
                            first.y as f32,
                            second.x as f32,
                            second.y as f32,
                            to.x as f32,
                            to.y as f32,
                        ),
                        PathCommand::Close => builder.close(),
                    }
                }
                if let Some(path) = builder.finish() {
                    pixmap.fill_path(
                        &path,
                        &paint(&run.colour),
                        FillRule::Winding,
                        transform,
                        None,
                    );
                }
            }
            Item::Shape(Shape {
                bounds,
                fill: Some(Paint::Solid { colour }),
                ..
            }) => {
                let rect = SkRect::from_xywh(
                    bounds.x as f32,
                    bounds.y as f32,
                    bounds.width as f32,
                    bounds.height as f32,
                )
                .unwrap();
                pixmap.fill_rect(rect, &paint(colour), transform, None);
            }
            other => panic!("not text: {other:?}"),
        }
    }
    pixmap
}

/// The red test page: `HI` in red, then `HI` in black, in DejaVu Sans Bold
/// at 20 mm, on one line of a frame 110 by 30 mm at (5, 5) mm.
fn red_page() -> (StudioDocument, ResourceStore) {
    let (store, hashes) = dejavu();
    let stories = json!([{
        "id": "s", "defaults": {"font": "f700", "size": 20000}, "text": "HI HI",
        "runs": [{"text": "HI ", "color": "#FF0000"}, {"text": "HI"}],
    }]);
    let elements = json!([frame("one", "s", "no-wrap", [5000, 5000, 110000, 30000])]);
    (document(&hashes, stories, elements), store)
}

/// The left edges, in micrometres, of the red run's glyphs and of the black
/// one's, and the right edge of the frame: the red run's pixels lie left of
/// the black run's first glyph.
fn split(scene: &PageScene) -> f64 {
    let runs = runs(groups(scene)[0]);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].colour.hex(), "#ff0000");
    runs[1].glyphs[0].x
}

/// How many pixels of a render, left and right of `split` pixels across,
/// are red, `(255, 0, 0)` within `tolerance` per channel, and how many are
/// black, every channel within `tolerance` of 0.
fn count(pixels: impl Iterator<Item = (u32, [u8; 3])>, split: u32, tolerance: u8) -> [u32; 4] {
    let mut counts = [0; 4];
    for (x, [red, green, blue]) in pixels {
        let side = usize::from(x >= split) * 2;
        if red >= 255 - tolerance && green <= tolerance && blue <= tolerance {
            counts[side] += 1;
        } else if red <= tolerance && green <= tolerance && blue <= tolerance {
            counts[side + 1] += 1;
        }
    }
    counts
}

/// Acceptance criterion 2, in RGBA: the red run's glyphs are red and the
/// black run's black, at 10 pixels per millimetre.
#[test]
fn a_red_run_is_red_in_an_rgba_render() {
    let (document, store) = red_page();
    let engine = RefCell::new(TextEngine::new());
    let options = SceneOptions {
        store: Some(&store),
        text: Some(&engine),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&document, "p", "o", &options).unwrap();
    let split = (split(&scene) * 0.01) as u32;
    let pixmap = render_rgba(&scene, &engine.borrow(), 0.01);
    let width = pixmap.width();
    let pixels = pixmap.pixels().iter().enumerate().map(|(index, pixel)| {
        let x = index as u32 % width;
        (x, [pixel.red(), pixel.green(), pixel.blue()])
    });
    let [red_left, black_left, red_right, black_right] = count(pixels, split, 0);
    // Two bold glyphs 20 mm tall cover thousands of pixels each.
    assert!(red_left > 10_000, "{red_left} red pixels");
    assert!(black_right > 10_000, "{black_right} black pixels");
    assert_eq!((black_left, red_right), (0, 0));
}

/// Acceptance criterion 2, in a PDF: a page written with krilla from the
/// scene's glyph runs, their outlines filled in their colour, which story
/// E4-23's backend replaces, rendered by poppler (`pdftoppm`) at 254 dpi,
/// 10 pixels per millimetre: the red run is red and the black run black,
/// with as many red pixels as the RGBA render within 2 %.
#[cfg(feature = "pdf")]
#[test]
fn a_red_run_is_red_in_the_pdf() {
    use krilla::color::rgb;
    use krilla::geom::{PathBuilder, Size};
    use krilla::page::PageSettings;
    use krilla::paint::{Fill, FillRule};
    use krilla::{Document, SerializeSettings};
    use pdf_support::{PdfTools, Tool};

    let test = "a_red_run_is_red_in_the_pdf";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let (document, store) = red_page();
    let engine = RefCell::new(TextEngine::new());
    let options = SceneOptions {
        store: Some(&store),
        text: Some(&engine),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&document, "p", "o", &options).unwrap();
    // Points per micrometre.
    let points = 72.0 / 25_400.0;
    let mut pdf = Document::new_with(SerializeSettings::default());
    let size = Size::from_wh(
        (scene.size.width * points) as f32,
        (scene.size.height * points) as f32,
    )
    .unwrap();
    let mut page = pdf.start_page_with(PageSettings::new(size));
    let mut surface = page.surface();
    surface.set_stroke(None);
    let engine = engine.borrow();
    for run in runs(groups(&scene)[0]) {
        let outlines = GlyphOutlines::new(engine.face_data(&run.font).unwrap()).unwrap();
        let at = |point: Point| ((point.x * points) as f32, (point.y * points) as f32);
        let mut builder = PathBuilder::new();
        for command in outlines.run(run) {
            match command {
                PathCommand::MoveTo(to) => {
                    let (x, y) = at(to);
                    builder.move_to(x, y);
                }
                PathCommand::LineTo(to) => {
                    let (x, y) = at(to);
                    builder.line_to(x, y);
                }
                PathCommand::QuadTo(control, to) => {
                    let ((x1, y1), (x, y)) = (at(control), at(to));
                    builder.quad_to(x1, y1, x, y);
                }
                PathCommand::CubicTo(first, second, to) => {
                    let ((x1, y1), (x2, y2), (x, y)) = (at(first), at(second), at(to));
                    builder.cubic_to(x1, y1, x2, y2, x, y);
                }
                PathCommand::Close => builder.close(),
            }
        }
        let [red, green, blue, _] = run.colour.rgba;
        surface.set_fill(Some(Fill {
            paint: rgb::Color::new(red, green, blue).into(),
            rule: FillRule::NonZero,
            ..Fill::default()
        }));
        surface.draw_path(&builder.finish().unwrap());
    }
    surface.finish();
    page.finish();
    let bytes = pdf.finish().unwrap();
    let path = pdf_support::scratch(test).join("text.pdf");
    std::fs::write(&path, bytes).unwrap();
    let render = tools.render_rgb(&path, 1, 254);
    let split = (split(&scene) * 0.01) as u32;
    let pixels = (0..render.height)
        .flat_map(|y| (0..render.width).map(move |x| (x, y)))
        .map(|(x, y)| (x, render.at(x, y)));
    // poppler's anti-aliasing leaves the edges in between; the insides are
    // the run's colour within 2 in 255.
    let [red_left, black_left, red_right, black_right] = count(pixels, split, 2);
    assert!(red_left > 10_000, "{red_left} red pixels");
    assert!(black_right > 10_000, "{black_right} black pixels");
    assert_eq!((black_left, red_right), (0, 0));
    let pixmap = render_rgba(&scene, &engine, 0.01);
    let width = pixmap.width();
    let rgba = pixmap.pixels().iter().enumerate().map(|(index, pixel)| {
        (
            index as u32 % width,
            [pixel.red(), pixel.green(), pixel.blue()],
        )
    });
    let [rgba_red, ..] = count(rgba, split, 2);
    let difference = (f64::from(red_left) - f64::from(rgba_red)).abs() / f64::from(rgba_red);
    assert!(
        difference < 0.02,
        "{red_left} red pixels in the PDF, {rgba_red} in RGBA"
    );
}
