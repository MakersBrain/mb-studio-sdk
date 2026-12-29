// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-13: the scene sets a text frame with a `path` along the path
//! element it names, each glyph turned to the path's tangent at the middle
//! of its character, as SVG's `textPath` sets it on the canvas.
//!
//! - `fixtures/scene/text-path/document.json` holds nine frames along
//!   nine paths: a quadratic arch in two runs of two faces and sizes, a
//!   closed circle of four cubic curves that the text runs past the end of,
//!   a polyline with two corners, two subpaths, an S curve with letter
//!   spacing, a slanted line off its box's middle turned by 30 degrees,
//!   whose frame is turned by 45, a cubic curve running right to left, a
//!   centred story of three paragraphs with a tab, a carriage return and a
//!   line separator, and an arch of ligatures, each placed as one
//!   character.
//! - Every glyph the scene draws lies on its path, the middle of its
//!   character within 1 µm of the point the path's own walk finds at its
//!   distance, and turns to within 0.01 degrees of the path's direction
//!   there: the walk is this test's, a flattening of each segment into
//!   65,536 chords.
//! - The scene places each character as Chromium does
//!   (`fixtures/scene/text-path/chromium.json`, which
//!   `scripts/generate_text_path_fixture.sh` writes from the fixture's
//!   `chromium.html`): its start within 1 µm and its rotation within 0.01
//!   degrees of Chromium's, and the characters Chromium hides past the
//!   path's end are not drawn.
//!
//! The faces are the subsets of DejaVu Sans in `fixtures/layout/fonts/`. The
//! crate archive, which cannot build `text-layout`, leaves this file and
//! `fixtures/scene/text-path/` out.
#![cfg(all(feature = "model", feature = "v5", feature = "text-layout"))]

use mb_studio_render::layout::{
    AlongPath, FontSources, FrameContext, PathCharacter, PathLayout, TextEngine, layout_on_path,
};
use mb_studio_render::model::{
    Container, DocumentLimits, Element, Story, StudioDocument, validate_value,
};
use mb_studio_render::scene::{
    BitmapText, Clip, DotClip, Geometry, Glyph, GlyphOutlines, GlyphRun, Group, Item, PageScene,
    PathCommand, Point, Rect, SceneErrorCode, SceneOptions, Transform, build_page_by_id,
    build_page_partial_by_id, path_length,
};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::{Value, json};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/scene/text-path");
const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout/fonts");

/// DejaVu Sans Book and Bold, the fixture's faces.
const FACES: [&str; 2] = ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"];

/// How far a glyph may lie from where the path and Chromium place it.
const MICROMETRE: f64 = 1.0;
/// How far, in degrees, a glyph may turn from the path's direction.
const DEGREES: f64 = 0.01;

/// The bytes of a face of `fixtures/layout/fonts/`.
fn face(file: &str) -> Vec<u8> {
    std::fs::read(format!("{FONTS}/{file}")).expect("a face")
}

/// A store holding the fixture's faces.
fn store() -> ResourceStore {
    let mut store = ResourceStore::new();
    for file in FACES {
        let bytes = face(file);
        store
            .put(&sha256_hex(&bytes), "font/ttf", bytes)
            .expect("the store takes the face");
    }
    store
}

/// The fixture's document as JSON.
fn value() -> Value {
    let text = std::fs::read_to_string(format!("{FIXTURE}/document.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// A package's document, validated.
fn package(value: Value) -> StudioDocument {
    validate_value(value, Container::Package, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// The scene of the fixture's page, its faces from `store`.
fn scene(document: &StudioDocument, store: &ResourceStore) -> PageScene {
    let options = SceneOptions {
        store: Some(store),
        ..SceneOptions::default()
    };
    build_page_by_id(document, "p1", "o-pdf", &options).unwrap_or_else(|error| panic!("{error}"))
}

/// The group of the element at `index`, its first placement.
fn group(scene: &PageScene, index: usize) -> &Group {
    scene
        .items
        .iter()
        .find_map(|item| match item {
            Item::Group(group) if group.element == Some(index) => Some(group),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no group of element {index}"))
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

/// Every glyph of a group's runs with the byte offset in the story's text
/// of its cluster: the runs' texts join to the start of the story's text.
fn glyphs(group: &Group) -> Vec<(usize, Glyph)> {
    let mut start = 0;
    let mut glyphs = Vec::new();
    for run in runs(group) {
        for glyph in &run.glyphs {
            glyphs.push((start + glyph.cluster as usize, *glyph));
        }
        start += run.text.len();
    }
    glyphs
}

/// The index of the element whose id is `id`.
fn index_of(document: &StudioDocument, id: &str) -> usize {
    document.pages[0]
        .elements
        .iter()
        .position(|element| element_id(element) == id)
        .unwrap_or_else(|| panic!("no element {id}"))
}

fn element_id(element: &Element) -> &str {
    match element {
        Element::Text { id, .. } | Element::Path { id, .. } => id.as_str(),
        _ => "",
    }
}

/// The story of the text frame at `index`, its path element and its offset.
fn frame_parts(document: &StudioDocument, index: usize) -> (&Story, &Element, u16) {
    let Element::Text {
        story,
        path: Some(path),
        ..
    } = &document.pages[0].elements[index]
    else {
        panic!("element {index} is not a text frame along a path");
    };
    let story = document
        .stories
        .iter()
        .find(|candidate| candidate.id == *story)
        .unwrap();
    let element = &document.pages[0].elements[index_of(document, path.element.as_str())];
    (story, element, u16::try_from(path.offset.0).unwrap())
}

/// The text frame at `index` laid out along its path.
fn laid_out(document: &StudioDocument, store: &ResourceStore, index: usize) -> PathLayout {
    let (story, path, offset) = frame_parts(document, index);
    let mut engine = TextEngine::new();
    layout_on_path(
        story,
        &document.fonts,
        &mut FrameContext {
            engine: &mut engine,
            sources: FontSources {
                store: Some(store),
                resources: &document.resources,
            },
            scale: None,
            dpi: None,
        },
        AlongPath {
            length: path_length(path).unwrap(),
            offset,
        },
    )
    .unwrap()
}

/// Every text frame of the fixture: the indices of the odd elements.
fn frames(document: &StudioDocument) -> Vec<usize> {
    (0..document.pages[0].elements.len())
        .filter(|&index| matches!(document.pages[0].elements[index], Element::Text { .. }))
        .collect()
}

/// The difference of two angles in degrees, from -180 to 180.
fn turn_between(a: f64, b: f64) -> f64 {
    (a - b + 540.0).rem_euclid(360.0) - 180.0
}

/// A path flattened by this test alone: the points of each segment at
/// 65,536 equal steps of its parameter, on the page, turned as the path's
/// rotation turns them, with the distance along the chords to each.
struct Flattened {
    points: Vec<(f64, f64)>,
    distances: Vec<f64>,
}

impl Flattened {
    fn new(path: &Element) -> Self {
        let Element::Path {
            commands,
            transform,
            ..
        } = path
        else {
            panic!("not a path");
        };
        let (x0, y0) = (transform.x.0 as f64, transform.y.0 as f64);
        let (w, h) = (
            transform.width.0.get() as f64,
            transform.height.0.get() as f64,
        );
        let (cx, cy) = (x0 + w / 2.0, y0 + h / 2.0);
        let radians = (transform.rotation.0 as f64 / 1000.0).to_radians();
        let (sin, cos) = radians.sin_cos();
        let place = |fx: f64, fy: f64| {
            let (x, y) = (x0 + fx * w - cx, y0 + fy * h - cy);
            (cx + x * cos - y * sin, cy + x * sin + y * cos)
        };
        let value: Value = serde_json::to_value(commands).unwrap();
        let mut flattened = Self {
            points: Vec::new(),
            distances: Vec::new(),
        };
        let (mut current, mut start) = ((0.0, 0.0), (0.0, 0.0));
        let steps = 1 << 16;
        for command in value.as_array().unwrap() {
            let values: Vec<f64> = command["values"]
                .as_array()
                .map(|values| values.iter().map(|v| v.as_f64().unwrap()).collect())
                .unwrap_or_default();
            let controls: Vec<(f64, f64)> = match command["kind"].as_str().unwrap() {
                "M" => {
                    current = (values[0], values[1]);
                    start = current;
                    continue;
                }
                "L" => vec![current, (values[0], values[1])],
                "Q" => vec![current, (values[0], values[1]), (values[2], values[3])],
                "C" => vec![
                    current,
                    (values[0], values[1]),
                    (values[2], values[3]),
                    (values[4], values[5]),
                ],
                _ => vec![current, start],
            };
            for step in 0..=steps {
                let t = f64::from(step) / f64::from(steps);
                let (fx, fy) = bezier(&controls, t);
                flattened.push(place(fx, fy), step == 0);
            }
            current = *controls.last().unwrap();
        }
        flattened
    }

    /// Adds `point`, the chord to it unless it is the `first` of its
    /// segment: the end of the segment before it, or of a subpath, which a
    /// move leaves without a chord.
    fn push(&mut self, point: (f64, f64), first: bool) {
        let last = self.distances.last().copied().unwrap_or(0.0);
        let distance = match self.points.last() {
            Some(&(x, y)) if !first => {
                last + ((point.0 - x).powi(2) + (point.1 - y).powi(2)).sqrt()
            }
            _ => last,
        };
        self.points.push(point);
        self.distances.push(distance);
    }

    fn length(&self) -> f64 {
        *self.distances.last().unwrap()
    }

    /// The point `distance` along the chords, and the direction of its chord
    /// in degrees.
    fn at(&self, distance: f64) -> ((f64, f64), f64) {
        let index = self
            .distances
            .partition_point(|&along| along < distance)
            .clamp(1, self.points.len() - 1);
        // A chord of no length, between subpaths or at a joint, is passed.
        let mut at = index;
        while self.distances[at] == self.distances[at - 1] && at + 1 < self.points.len() {
            at += 1;
        }
        let (a, b) = (self.points[at - 1], self.points[at]);
        let span = self.distances[at] - self.distances[at - 1];
        let t = ((distance - self.distances[at - 1]) / span).clamp(0.0, 1.0);
        let point = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
        (point, (b.1 - a.1).atan2(b.0 - a.0).to_degrees())
    }
}

/// The point at `t` of the Bézier curve of `controls`, by de Casteljau.
fn bezier(controls: &[(f64, f64)], t: f64) -> (f64, f64) {
    let mut points = controls.to_vec();
    while points.len() > 1 {
        points = points
            .windows(2)
            .map(|pair| {
                (
                    pair[0].0 + t * (pair[1].0 - pair[0].0),
                    pair[0].1 + t * (pair[1].1 - pair[0].1),
                )
            })
            .collect();
    }
    points[0]
}

/// The story E4-13 criterion: every glyph the scene draws lies on its path,
/// the middle of its character within 1 µm of the point this test's own
/// walk of the path finds at the character's distance, turned to within
/// 0.01 degrees of the path's direction there, and no character past the
/// path's end is drawn.
#[test]
fn every_glyph_lies_on_its_path_turned_to_its_tangent() {
    let store = store();
    let document = package(value());
    let scene = scene(&document, &store);
    let mut checked = 0;
    for index in frames(&document) {
        let (_, path, offset) = frame_parts(&document, index);
        let group = group(&scene, index);
        // Neither turned by the frame's rotation nor clipped to its box.
        assert_eq!((group.transform, group.clip.is_none()), (None, true));
        let laid = laid_out(&document, &store, index);
        let own = Flattened::new(path);
        assert!(
            (own.length() - laid.length).abs() < 0.05,
            "{index}: {} against {}",
            own.length(),
            laid.length
        );
        let start = own.length() * f64::from(offset) / 1000.0;
        let drawn = glyphs(group);
        for character in &laid.characters {
            let paragraph = &laid.story.paragraphs[character.paragraph];
            let cluster = &paragraph.layout.clusters[character.clusters.start as usize];
            let at = paragraph.start.byte as usize + cluster.text.start.byte as usize;
            let glyph = drawn.iter().find(|(offset, _)| *offset == at);
            if character.past_end {
                assert!(glyph.is_none(), "{index}: {at} is drawn past the end");
                continue;
            }
            let end = paragraph.start.byte as usize + cluster.text.end.byte as usize;
            let character_text = &laid.text[at..end];
            let Some((_, glyph)) = glyph else {
                panic!("{index}: {at} ({character_text:?}) is not drawn");
            };
            let degrees = glyph.rotation as f64 / 1000.0;
            let (sin, cos) = degrees.to_radians().sin_cos();
            let half = character.advance / 2.0;
            let middle = (glyph.x + half * cos, glyph.y + half * sin);
            let (point, direction) = own.at(start + character.middle() - laid.start);
            let off = ((middle.0 - point.0).powi(2) + (middle.1 - point.1).powi(2)).sqrt();
            assert!(
                off <= MICROMETRE,
                "{index}: {character_text:?} lies {off} µm from its tangent point"
            );
            let turned = turn_between(degrees, direction).abs();
            assert!(
                turned <= DEGREES,
                "{index}: {character_text:?} turns {degrees} against the path's {direction}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 167);
}

/// The scene places each character as Chromium's `textPath` does: its start
/// within 1 µm and its rotation within 0.01 degrees of Chromium's, and the
/// characters Chromium hides past the path's end are not drawn; the path's
/// length is Chromium's, within 1 µm.
#[test]
fn every_character_lands_where_chromium_sets_it() {
    let store = store();
    let document = package(value());
    let scene = scene(&document, &store);
    let text = std::fs::read_to_string(format!("{FIXTURE}/chromium.json")).unwrap();
    let chromium: Value = serde_json::from_str(&text).unwrap();
    let frames = chromium["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 9);
    let mut compared = 0;
    let mut hidden = 0;
    let mut ligated = 0;
    for frame in frames {
        let index = index_of(&document, frame["element"].as_str().unwrap());
        let (story, path, _) = frame_parts(&document, index);
        let length = path_length(path).unwrap();
        let theirs = frame["length"].as_f64().unwrap();
        assert!(
            (length - theirs).abs() <= MICROMETRE,
            "{index}: {length} against Chromium's {theirs}"
        );
        let drawn = glyphs(group(&scene, index));
        let characters = frame["characters"].as_array().unwrap();
        // Every story here is laid out in ASCII, its line separator a
        // space: one UTF-16 code unit of the story, one byte of the laid-out
        // text and one glyph per character.
        assert_eq!(characters.len(), story.text.encode_utf16().count());
        for (at, character) in characters.iter().enumerate() {
            let glyph = drawn.iter().find(|(offset, _)| *offset == at);
            if character.is_null() {
                assert!(
                    glyph.is_none(),
                    "{index}: Chromium hides {at}, the scene draws it"
                );
                hidden += 1;
                continue;
            }
            let Some((_, glyph)) = glyph else {
                // A ligature's later characters have no glyph of their own:
                // the ligature's is its first's, which Chromium turns, as
                // the scene does, as one character.
                let (_, first) = drawn
                    .iter()
                    .filter(|(offset, _)| *offset < at)
                    .max_by_key(|(offset, _)| *offset)
                    .unwrap_or_else(|| panic!("{index}: Chromium draws {at}, the scene does not"));
                let rotation = character["rotation"].as_f64().unwrap();
                let turned = turn_between(first.rotation as f64 / 1000.0, rotation).abs();
                assert!(
                    turned <= DEGREES,
                    "{index}: {at} turns {turned} from Chromium's"
                );
                ligated += 1;
                continue;
            };
            let start = &character["start"];
            let (x, y) = (start[0].as_f64().unwrap(), start[1].as_f64().unwrap());
            let off = ((glyph.x - x).powi(2) + (glyph.y - y).powi(2)).sqrt();
            assert!(
                off <= MICROMETRE,
                "{index}: {at} lies {off} µm from Chromium's"
            );
            let rotation = character["rotation"].as_f64().unwrap();
            let turned = turn_between(glyph.rotation as f64 / 1000.0, rotation).abs();
            assert!(
                turned <= DEGREES,
                "{index}: {at} turns {turned} from Chromium's"
            );
            compared += 1;
        }
    }
    assert_eq!(hidden, 25);
    assert_eq!((compared, ligated), (167, 6));
}

/// The circle's text runs past its end, 25 characters of the 30 hidden, as
/// Chromium hides them, and does not wrap round the closed path: the
/// layout overflows, and the run's text stops at the first hidden
/// character. The other frames fit.
#[test]
fn characters_past_the_end_are_not_drawn_and_the_layout_overflows() {
    let store = store();
    let document = package(value());
    let scene = scene(&document, &store);
    for index in frames(&document) {
        let laid = laid_out(&document, &store, index);
        let circle = index == index_of(&document, "text-circle");
        assert_eq!(laid.overflows, circle, "{index}");
        let past = laid
            .characters
            .iter()
            .filter(|character| character.past_end)
            .count();
        assert_eq!(past, if circle { 25 } else { 0 }, "{index}");
    }
    let circle = group(&scene, index_of(&document, "text-circle"));
    let [run] = runs(circle)[..] else {
        panic!("not one run");
    };
    assert_eq!(run.text, "Round");
    assert_eq!(run.glyphs.len(), 5);
}

/// A story in the bitmap face is set straight in its frame and turned by its
/// rotation, as v5 prints it (E1 decision T8): in whole dots, clipped to its
/// box on dots (story E4-11, decision 22). So is a story that mixes it with
/// an outline face, clipped to its box, its run in the face in whole dots
/// beside its glyph runs (story E4-51).
#[test]
fn a_story_in_the_bitmap_face_stays_straight() {
    let store = store();
    let mut value = value();
    value["fonts"].as_array_mut().unwrap().push(
        json!({"id": "bitmap", "family": "Built-in 8x8", "weight": 400, "style": "normal",
                     "source": {"builtin": "bitmap-8x8"}}),
    );
    let stories = value["stories"].as_array_mut().unwrap();
    // The rotated frame all in the bitmap face, the arch's second run in it.
    stories[5]["defaults"]["font"] = json!("bitmap");
    stories[0]["runs"][1]["font"] = json!("bitmap");
    let document = package(value);
    let options = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    let (scene, pending) = build_page_partial_by_id(&document, "p1", "o-pdf", &options).unwrap();
    let (arch, rotated) = (
        index_of(&document, "text-arch"),
        index_of(&document, "text-rotated"),
    );
    assert!(pending.is_empty(), "{pending:?}");
    // The rotated frame turned by its own rotation, not along its path, its
    // clip in its one bitmap text, not its group: the frame's box, 60 by
    // 10 mm at (110, 110) mm, on dots as story E4-11 places it, at decision
    // 20's 300 dpi for a document whose profiles have none.
    let turned = group(&scene, rotated);
    assert_eq!(turned.clip, None);
    assert!(matches!(
        turned.transform,
        Some(Transform::Rotate {
            millidegrees: 45_000,
            ..
        })
    ));
    let [Item::BitmapText(text)] = turned.items.as_slice() else {
        panic!("{:?}", turned.items);
    };
    assert!(
        (text.dot - 25_400.0 / 300.0).abs() < 0.000_5,
        "{}",
        text.dot
    );
    assert!(!text.cells.is_empty());
    assert_eq!(
        text.clip,
        Some(DotClip {
            x: 1300,
            y: 1299,
            width: 709,
            height: Some(118),
        })
    );
    // The arch, with one run in the bitmap face and one not, is set
    // straight too: clipped to its box, which does not turn, as no frame
    // along a path is.
    let mixed = group(&scene, arch);
    assert_eq!(
        mixed.clip,
        Some(Clip::Rect(Rect {
            x: 10_000.0,
            y: 20_000.0,
            width: 80_000.0,
            height: 20_000.0,
        }))
    );
    assert_eq!(mixed.transform, None);
    let cells: Vec<&BitmapText> = mixed
        .items
        .iter()
        .filter_map(|item| match item {
            Item::BitmapText(text) => Some(text),
            _ => None,
        })
        .collect();
    assert!(!runs(mixed).is_empty());
    assert!(!cells.is_empty() && cells.iter().all(|text| !text.cells.is_empty()));
    // On the dots of decision 20's 300 dpi, clipped to the box on dots.
    assert!(
        cells
            .iter()
            .all(|text| (text.dot - 25_400.0 / 300.0).abs() < 0.000_5 && text.clip.is_some())
    );
}

/// A path that names nothing, or names an element that is not a path, which
/// `validate` refuses (rule 2), is `scene.reference`.
#[test]
fn a_path_that_names_no_path_is_a_reference_error() {
    let store = store();
    let options = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    for target in ["nothing", "text-circle"] {
        let mut value = value();
        value["pages"][0]["elements"][1]["path"]["element"] = json!(target);
        let document: StudioDocument = serde_json::from_value(value).unwrap();
        let error = build_page_by_id(&document, "p1", "o-pdf", &options).unwrap_err();
        assert_eq!(
            (error.code, error.element),
            (SceneErrorCode::Reference, Some(1)),
            "{target}"
        );
    }
}

/// On a path without length nothing is drawn, and the layout overflows.
#[test]
fn a_path_without_length_draws_nothing() {
    let store = store();
    let mut value = value();
    value["pages"][0]["elements"][0]["commands"] =
        json!([{"kind": "M", "values": [0.5, 0.5]}, {"kind": "L", "values": [0.5, 0.5]}]);
    let document = package(value);
    let scene = scene(&document, &store);
    assert!(group(&scene, 1).items.is_empty());
    let laid = laid_out(&document, &store, 1);
    assert_eq!(laid.length, 0.0);
    assert!(laid.overflows);
    assert!(laid.characters.iter().all(|character| character.past_end));
}

/// An underlined run is preceded by its underline, one quadrilateral along
/// each of its characters' advances, the face's underline position below
/// its baseline, as Chromium draws a `textPath`'s underline.
#[test]
fn an_underline_follows_the_path_one_piece_per_character() {
    let store = store();
    let underlined = || {
        let mut value = value();
        value["stories"][2]["defaults"]["underline"] = json!(true);
        value
    };
    let document = package(underlined());
    let scene = scene(&document, &store);
    let index = index_of(&document, "text-corner");
    let frame = group(&scene, index);
    let [Item::Shape(shape), Item::GlyphRun(run)] = frame.items.as_slice() else {
        panic!("{:?}", frame.items);
    };
    let Geometry::Path { commands, .. } = &shape.geometry else {
        panic!("{:?}", shape.geometry);
    };
    let laid = laid_out(&document, &store, index);
    assert_eq!(commands.len(), 5 * run.glyphs.len());
    for (quad, (glyph, character)) in commands
        .chunks(5)
        .zip(run.glyphs.iter().zip(&laid.characters))
    {
        let [
            PathCommand::MoveTo(a),
            PathCommand::LineTo(b),
            PathCommand::LineTo(c),
            PathCommand::LineTo(d),
            PathCommand::Close,
        ] = quad
        else {
            panic!("{quad:?}");
        };
        let (sin, cos) = (glyph.rotation as f64 / 1000.0).to_radians().sin_cos();
        // Its top edge as long as the character's advance, along its
        // baseline, and its sides square to it.
        let along = |from: &Point, to: &Point| (to.x - from.x) * cos + (to.y - from.y) * sin;
        let down = |from: &Point, to: &Point| -(to.x - from.x) * sin + (to.y - from.y) * cos;
        let origin = Point {
            x: glyph.x,
            y: glyph.y,
        };
        assert!((along(a, b) - character.advance).abs() < 0.01);
        assert!(along(&origin, a).abs() < 0.01);
        // The DejaVu subset's underline: its top 40 units of the em below the
        // baseline, 90 units thick, at 4 mm.
        assert!((down(&origin, a) - 40.0 / 2048.0 * 4000.0).abs() < 0.01);
        assert!((down(a, d) - 90.0 / 2048.0 * 4000.0).abs() < 0.01);
        assert!((down(b, c) - 90.0 / 2048.0 * 4000.0).abs() < 0.01);
    }

    // Through a profile at 72 dpi, where a dot is 352.8 µm, more than the
    // rule's 175.8 µm at 4 mm, the rule is a dot thick, where it starts.
    let mut thermal = underlined();
    thermal["outputs"].as_array_mut().unwrap().push(json!({
        "id": "o-thermal", "name": "Thermal", "kind": "image",
        "colour": {"space": "mono"}, "dpi": 72
    }));
    let document = package(thermal);
    let options = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&document, "p1", "o-thermal", &options).unwrap();
    assert_eq!(scene.dpi, Some(72));
    let [Item::Shape(shape), Item::GlyphRun(run)] = group(&scene, index).items.as_slice() else {
        panic!("not one underlined run");
    };
    let Geometry::Path { commands, .. } = &shape.geometry else {
        panic!("{:?}", shape.geometry);
    };
    assert_eq!(commands.len(), 5 * run.glyphs.len());
    let dot = 25_400.0 / 72.0;
    assert!(90.0 / 2048.0 * 4000.0 < dot);
    for (quad, glyph) in commands.chunks(5).zip(&run.glyphs) {
        let [PathCommand::MoveTo(a), _, _, PathCommand::LineTo(d), _] = quad else {
            panic!("{quad:?}");
        };
        let (sin, cos) = (glyph.rotation as f64 / 1000.0).to_radians().sin_cos();
        let down = -(d.x - a.x) * sin + (d.y - a.y) * cos;
        let origin_down = -(a.x - glyph.x) * sin + (a.y - glyph.y) * cos;
        assert!((down - dot).abs() < 0.01, "{down}");
        assert!((origin_down - 40.0 / 2048.0 * 4000.0).abs() < 0.01);
    }
}

/// The underline position and thickness of a face's `post` table, in ems.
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

/// Each underlined run has an underline of its own, along its own
/// characters, from its own face at its own size: the arch's 6 mm Bold run
/// and 4 mm Book run.
#[test]
fn each_underlined_run_is_underlined_along_its_own_characters() {
    let store = store();
    let mut value = value();
    value["stories"][0]["defaults"]["underline"] = json!(true);
    let document = package(value);
    let scene = scene(&document, &store);
    let index = index_of(&document, "text-arch");
    let [
        Item::Shape(first),
        Item::GlyphRun(bold),
        Item::Shape(second),
        Item::GlyphRun(book),
    ] = group(&scene, index).items.as_slice()
    else {
        panic!("not two underlined runs");
    };
    assert_eq!(
        (bold.text.as_str(), book.text.as_str()),
        ("Handmade ", "with care")
    );
    let laid = laid_out(&document, &store, index);
    let mut characters = laid.characters.iter();
    for (shape, run, file, size) in [
        (first, bold, FACES[1], 6000.0),
        (second, book, FACES[0], 4000.0),
    ] {
        let (position, thickness) = post_underline(&face(file));
        let Geometry::Path { commands, .. } = &shape.geometry else {
            panic!("{:?}", shape.geometry);
        };
        assert_eq!(commands.len(), 5 * run.glyphs.len());
        for (quad, glyph) in commands.chunks(5).zip(&run.glyphs) {
            let character = characters.next().unwrap();
            let [
                PathCommand::MoveTo(a),
                PathCommand::LineTo(b),
                _,
                PathCommand::LineTo(d),
                _,
            ] = quad
            else {
                panic!("{quad:?}");
            };
            let (sin, cos) = (glyph.rotation as f64 / 1000.0).to_radians().sin_cos();
            let along = |from: &Point, to: &Point| (to.x - from.x) * cos + (to.y - from.y) * sin;
            let down = |from: &Point, to: &Point| -(to.x - from.x) * sin + (to.y - from.y) * cos;
            let origin = Point {
                x: glyph.x,
                y: glyph.y,
            };
            assert!(along(&origin, a).abs() < 0.01);
            assert!((along(a, b) - character.advance).abs() < 0.01);
            assert!((down(&origin, a) + position * size).abs() < 0.01);
            assert!((down(a, d) - thickness * size).abs() < 0.01);
        }
    }
    assert!(characters.next().is_none());
}

/// A line feed, a carriage return, a tab and a line separator are laid out
/// as spaces, one each, as Chromium lays them out in SVG text: the breaks
/// frame's story stays on one line, each character starting where the one
/// before it ends, so the text after the line separator carries on along
/// the path, and its glyph runs hold the spaces.
#[test]
fn breaks_and_tabs_are_spaces_and_the_text_carries_on() {
    let store = store();
    let document = package(value());
    let index = index_of(&document, "text-breaks");
    let (story, _, _) = frame_parts(&document, index);
    assert_eq!(
        story.text.as_str(),
        "Line one\nLine\ttwo\r\nthree\u{2028}four"
    );
    let laid = laid_out(&document, &store, index);
    assert_eq!(laid.text, "Line one Line two  three four");
    assert_eq!(laid.story.paragraphs.len(), 1);
    assert_eq!(laid.story.paragraphs[0].layout.lines.len(), 1);
    assert_eq!(laid.characters.len(), 29);
    for pair in laid.characters.windows(2) {
        assert!((pair[1].at - (pair[0].at + pair[0].advance)).abs() < 0.001);
    }
    let space = laid.characters[4].advance;
    for at in [8, 13, 17, 18, 24] {
        assert!((laid.characters[at].advance - space).abs() < 0.001, "{at}");
    }
    let scene = scene(&document, &store);
    let group = group(&scene, index);
    let text: String = runs(group).iter().map(|run| run.text.as_str()).collect();
    assert_eq!(text, laid.text);
    assert_eq!(glyphs(group).len(), 29);
}

/// A paragraph separator is laid out as a space too, as Chromium lays it
/// out, and the text after it carries on along the path; and the other
/// characters Unicode breaks a line at, a vertical tab, a form feed and a
/// next line, break none along a path either: each story is one line.
#[test]
fn a_paragraph_separator_is_a_space_and_nothing_breaks_the_line() {
    let store = store();
    for text in [
        "one\u{2029}two",
        "one\u{b}two",
        "one\u{c}two",
        "one\u{85}two",
    ] {
        let mut broken = value();
        broken["stories"][2]["text"] = json!(text);
        let document = package(broken);
        let index = index_of(&document, "text-corner");
        let laid = laid_out(&document, &store, index);
        assert_eq!(laid.story.paragraphs.len(), 1, "{text:?}");
        assert_eq!(laid.story.paragraphs[0].layout.lines.len(), 1, "{text:?}");
        assert_eq!(laid.characters.len(), 7, "{text:?}");
        for pair in laid.characters.windows(2) {
            assert!((pair[1].at - (pair[0].at + pair[0].advance)).abs() < 0.001);
        }
        let scene = scene(&document, &store);
        let group = group(&scene, index);
        let drawn: String = runs(group).iter().map(|run| run.text.as_str()).collect();
        assert_eq!(drawn, laid.text, "{text:?}");
        if text.contains('\u{2029}') {
            assert_eq!(laid.text, "one two");
            let space = {
                let mut value = value();
                value["stories"][2]["text"] = json!("one two");
                laid_out(&package(value), &store, index).characters[3].advance
            };
            assert!((laid.characters[3].advance - space).abs() < 0.001);
            assert_eq!(glyphs(group).len(), 7);
        }
    }
}

/// A character whose middle lies at the path's end, to the micrometre, is
/// drawn, and the one after it is not: three H at 2.048 mm, whose advances
/// are the face's 2048 units to the em in whole micrometres, along a line
/// as long as the middle of the second.
#[test]
fn a_character_whose_middle_is_at_the_end_is_drawn() {
    let store = store();
    let shaped = |width: u64| {
        let mut value = value();
        value["stories"][2]["text"] = json!("HHH");
        value["stories"][2]["defaults"]["size"] = json!(2048);
        let path = &mut value["pages"][0]["elements"][4];
        assert_eq!(path["id"], "path-corner");
        path["commands"] =
            json!([{"kind": "M", "values": [0, 0.5]}, {"kind": "L", "values": [1, 0.5]}]);
        path["transform"]["width"] = json!(width);
        package(value)
    };
    let document = shaped(100_000);
    let index = index_of(&document, "text-corner");
    let middle = laid_out(&document, &store, index).characters[1].middle();
    assert_eq!(middle.fract(), 0.0, "{middle}");
    let document = shaped(middle as u64);
    let laid = laid_out(&document, &store, index);
    assert_eq!(laid.length, middle);
    let past: Vec<_> = laid
        .characters
        .iter()
        .map(|character| character.past_end)
        .collect();
    assert_eq!(past, [false, false, true]);
    assert!(laid.overflows);
    let scene = scene(&document, &store);
    let [run] = runs(group(&scene, index))[..] else {
        panic!("not one run");
    };
    assert_eq!((run.text.as_str(), run.glyphs.len()), ("HH", 2));
}

/// A character that a negative letter spacing moves before the path's
/// start, its middle there, is not drawn, as SVG hides it, but the
/// characters after it are, and the run keeps its text: an i, 1.11 mm at
/// 4 mm, less 1.5 mm, then three W.
#[test]
fn a_character_before_the_start_is_hidden_and_the_text_after_it_stays() {
    let store = store();
    let mut value = value();
    value["stories"][2]["text"] = json!("iWWW");
    value["stories"][2]["defaults"]["letterSpacing"] = json!(-1500);
    let document = package(value);
    let index = index_of(&document, "text-corner");
    let laid = laid_out(&document, &store, index);
    let middles: Vec<_> = laid.characters.iter().map(PathCharacter::middle).collect();
    assert!(middles[0] < 0.0, "{middles:?}");
    assert!(
        middles[1..].iter().all(|middle| *middle > 0.0),
        "{middles:?}"
    );
    assert!(!laid.overflows);
    let scene = scene(&document, &store);
    let [run] = runs(group(&scene, index))[..] else {
        panic!("not one run");
    };
    assert_eq!(run.text, "iWWW");
    let clusters: Vec<_> = run.glyphs.iter().map(|glyph| glyph.cluster).collect();
    assert_eq!(clusters, [1, 2, 3]);
}

/// A frame and its path in the same zone are drawn again in the zone that
/// clones it, the text along the clone of the path; a frame in a zone whose
/// path is in none follows the one path in every clone.
#[test]
fn a_zone_s_clone_of_the_frame_follows_the_clone_of_its_path() {
    let store = store();
    for path_in_zone in [true, false] {
        let mut value = value();
        value["pages"][0]["zones"] = json!([
            {"id": "z1", "bounds": {"x": 0, "y": 0, "width": 200000, "height": 95000}},
            {"id": "z2", "bounds": {"x": 0, "y": 95000, "width": 200000, "height": 95000},
             "cloneOf": "z1"}
        ]);
        let elements = value["pages"][0]["elements"].as_array_mut().unwrap();
        elements[5]["constraints"] = json!({"zone": "z1"});
        if path_in_zone {
            elements[4]["constraints"] = json!({"zone": "z1"});
        }
        let document = package(value);
        let scene = scene(&document, &store);
        let placements: Vec<&Group> = scene
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Group(group) if group.element == Some(5) => Some(group),
                _ => None,
            })
            .collect();
        let [first, clone] = placements[..] else {
            panic!("{} placements", placements.len());
        };
        let shift = if path_in_zone { 95_000.0 } else { 0.0 };
        let (first, clone) = (glyphs(first), glyphs(clone));
        assert_eq!(first.len(), clone.len());
        for ((_, a), (_, b)) in first.iter().zip(&clone) {
            assert_eq!((a.x, a.rotation), (b.x, b.rotation));
            assert!((b.y - a.y - shift).abs() < 0.001, "{} against {}", b.y, a.y);
        }
    }
}

/// A glyph's turn travels in the scene's JSON form, which reads it back,
/// and a glyph that does not turn leaves it out.
#[test]
fn a_glyph_s_rotation_reads_back_from_json() {
    let store = store();
    let document = package(value());
    let scene = scene(&document, &store);
    let json = scene.to_json();
    assert!(json.contains("\"rotation\":"));
    assert_eq!(PageScene::from_json(&json).unwrap(), scene);
    let straight = Glyph {
        id: 1,
        x: 1.0,
        y: 2.0,
        cluster: 0,
        rotation: 0,
    };
    assert_eq!(
        serde_json::to_string(&straight).unwrap(),
        r#"{"id":1,"x":1.0,"y":2.0,"cluster":0}"#
    );
}

/// `GlyphOutlines` turns a glyph about its origin by its rotation: a quarter
/// turn moves each point of the glyph's outline exactly, and the slant
/// leans along the turned baseline.
#[test]
fn a_turned_glyph_s_outline_is_its_outline_turned() {
    let bytes = face(FACES[0]);
    let outlines = GlyphOutlines::new(&bytes).unwrap();
    let origin = Point {
        x: 50_000.0,
        y: 40_000.0,
    };
    let run = |rotation: i64, slant: u16| GlyphRun {
        font: String::new(),
        size: 4000.0,
        colour: mb_studio_render::scene::Colour {
            rgba: [0, 0, 0, 255],
            spot: None,
        },
        slant,
        glyphs: vec![Glyph {
            id: 36,
            x: origin.x,
            y: origin.y,
            cluster: 0,
            rotation,
        }],
        text: "A".to_owned(),
        alpha: 1000,
    };
    let points = |commands: Vec<PathCommand>| -> Vec<Point> {
        commands
            .into_iter()
            .flat_map(|command| match command {
                PathCommand::MoveTo(to) | PathCommand::LineTo(to) => vec![to],
                PathCommand::QuadTo(control, to) => vec![control, to],
                PathCommand::CubicTo(first, second, to) => vec![first, second, to],
                PathCommand::Close => Vec::new(),
            })
            .collect()
    };
    for slant in [0, 213] {
        let straight = points(outlines.run(&run(0, slant)));
        assert!(!straight.is_empty());
        for (rotation, turn) in [
            (
                90_000,
                (|x: f64, y: f64| (-y, x)) as fn(f64, f64) -> (f64, f64),
            ),
            (180_000, |x, y| (-x, -y)),
            (270_000, |x, y| (y, -x)),
        ] {
            let turned = points(outlines.run(&run(rotation, slant)));
            assert_eq!(turned.len(), straight.len());
            for (a, b) in straight.iter().zip(&turned) {
                let (x, y) = turn(a.x - origin.x, a.y - origin.y);
                assert!(
                    (origin.x + x - b.x).abs() < 0.0015 && (origin.y + y - b.y).abs() < 0.0015,
                    "{rotation}: {a:?} turns to {b:?}"
                );
            }
        }
    }
}

/// A right-to-left run is set in its line's visual order, as Chromium sets
/// it in a left-to-right `<text>`: its last character first along the path
/// (decision 11: laid out, not tested further).
#[test]
fn a_right_to_left_run_is_set_in_visual_order() {
    let store = store();
    let mut value = value();
    value["stories"][5]["text"] = json!("\u{5d0}\u{5d1}\u{5d2}");
    let document = package(value);
    let laid = laid_out(&document, &store, index_of(&document, "text-rotated"));
    let starts: Vec<u32> = laid
        .characters
        .iter()
        .map(|character| {
            laid.story.paragraphs[0].layout.clusters[character.clusters.start as usize]
                .text
                .start
                .byte
        })
        .collect();
    assert_eq!(starts, [4, 2, 0]);
}
