// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stories E3-01 and E3-02: `mb_studio_render::project`, the projection of a
//! v6 page onto the v5 document today's renderer draws, held to the thermal
//! records of the corpus (`tests/thermal_records.rs`). Each converted golden,
//! `fixtures/expected/<name>.mbs.json` (the four of the repository's
//! `fixtures/v6/converted/` are copies of four of them), is projected for its
//! thermal profile in the form the editor prints, and rendered as the records
//! were made.
//!
//! Every golden prints its record's `editor` raster, but the five whose
//! record has a `v6` raster, which they print instead: `image-crop-small`,
//! and `images`, the editor's dots with its two crops of a 1,200-pixel image
//! read in permille (E1 question 4), and `colours`, `elements` and
//! `media-continuous-fit`, whose line the SDK drew along its box's diagonal,
//! which v6 holds as that diagonal in a box of no height (story E3-52). The
//! seven whose record lists editor drawings print them as the SVG drawings
//! the editor sends to print (story E3-02).
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use base64::Engine as _;
use mb_studio_render::project::{ProjectErrorCode, ProjectOptions};
use mb_studio_render::store::ResourceStore;
use mb_studio_render::v5::Document;
use mb_studio_render::v5::document::{Bounds, Common, Element, Transform};
use serde_json::{Value, json};

use support::{corpus, fixtures, golden, project_golden, raster_record};

/// The goldens whose thermal record lists no editor drawing, as story E3-01
/// lists them, `image-crop-small` apart.
const WITHOUT_DRAWINGS: [&str; 10] = [
    "colours",
    "example-label",
    "images",
    "media-continuous-fit",
    "media-continuous-fixed",
    "media-rectangle",
    "media-round",
    "product-label",
    "resources",
    "sdk-v5-text",
];

/// The goldens whose thermal record lists editor drawings, which story E3-02
/// draws.
const WITH_DRAWINGS: [&str; 7] = [
    "atelier-products",
    "common",
    "elements",
    "groups",
    "shapes-drawn",
    "template",
    "text",
];

fn thermal() -> ProjectOptions<'static> {
    ProjectOptions {
        thermal: true,
        ..ProjectOptions::default()
    }
}

fn agent() -> ProjectOptions<'static> {
    ProjectOptions::default()
}

fn record(name: &str) -> Value {
    let path = fixtures("expected").join(format!("{name}.thermal.json"));
    serde_json::from_slice(&fs::read(&path).unwrap()).unwrap()
}

/// The document the editor sends to print the file, `<name>.thermal-input.json`.
fn print_input(name: &str) -> Document {
    let path = fixtures("v5").join(format!("{name}.thermal-input.json"));
    Document::from_json(&fs::read_to_string(&path).unwrap()).unwrap()
}

/// The ids of the elements the record lists as editor drawings.
fn drawings(name: &str) -> BTreeSet<String> {
    record(name)["editorDrawings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|drawing| drawing["id"].as_str().unwrap().to_owned())
        .collect()
}

fn projected(name: &str, options: &ProjectOptions<'_>) -> Document {
    project_golden(&golden(name), options).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn element_id(element: &Element) -> &str {
    &common(element).id
}

fn common(element: &Element) -> &Common {
    match element {
        Element::Text { common, .. }
        | Element::Image { common, .. }
        | Element::Svg { common, .. }
        | Element::Line { common, .. }
        | Element::Rectangle { common, .. }
        | Element::Ellipse { common, .. }
        | Element::Triangle { common, .. }
        | Element::Barcode { common, .. }
        | Element::QrCode { common, .. }
        | Element::Group { common, .. } => common,
    }
}

fn crop_of(document: &Document, id: &str) -> Option<Bounds> {
    document.elements.iter().find_map(|element| match element {
        Element::Image { common, crop, .. } if common.id == id => *crop,
        _ => None,
    })
}

fn crop_values(crop: Option<Bounds>) -> Option<[i64; 4]> {
    crop.map(|crop| [crop.x, crop.y, crop.width, crop.height])
}

#[test]
fn the_corpus_splits_as_the_story_lists_it() {
    let mut names: Vec<&str> = WITHOUT_DRAWINGS.to_vec();
    names.extend(WITH_DRAWINGS);
    names.push("image-crop-small");
    names.sort_unstable();
    assert_eq!(names, corpus());
    for name in WITH_DRAWINGS {
        assert!(!drawings(name).is_empty(), "{name}");
    }
    for name in WITHOUT_DRAWINGS.iter().chain(&["image-crop-small"]) {
        assert!(drawings(name).is_empty(), "{name}");
    }
}

/// The goldens whose record has a `v6` raster, which they print in place of
/// their `editor` raster on purpose: crops read in permille (E1 question 4),
/// and lines whose box has a height (story E3-52).
const V6_RECORDS: [&str; 5] = [
    "colours",
    "elements",
    "image-crop-small",
    "images",
    "media-continuous-fit",
];

/// A record's `v6` raster without its reason, which must start with the
/// decision or story it follows.
fn v6_raster(name: &str) -> Value {
    let mut v6 = record(name)["v6"].clone();
    let reason = v6.as_object_mut().unwrap().remove("reason").unwrap();
    let decision = if name.starts_with("image") {
        "E1 question 4: "
    } else {
        "E3-52: "
    };
    assert!(reason.as_str().unwrap().starts_with(decision), "{name}");
    v6
}

#[test]
fn each_golden_without_an_editor_drawing_prints_its_record_raster() {
    for name in corpus() {
        assert_eq!(
            record(&name).get("v6").is_some(),
            V6_RECORDS.contains(&name.as_str()),
            "{name}"
        );
    }
    for name in WITHOUT_DRAWINGS.iter().chain(&["image-crop-small"]) {
        let expected = if V6_RECORDS.contains(name) {
            v6_raster(name)
        } else {
            record(name)["editor"].clone()
        };
        let document = projected(name, &thermal());
        assert_eq!(raster_record(name, &document), expected, "{name}");
    }
}

/// `images` crops a 1,200-pixel image twice, which the converter reports
/// with `image.crop_output_changes`: v6 reads the crop in permille of the
/// image, v5 read the same numbers as pixels, so it prints other dots than
/// its `editor` record, its `v6` record. That is what the editor sends to
/// print with those two crops read in permille, and nothing else changes.
#[test]
fn images_prints_the_editor_s_dots_with_its_crops_read_in_permille() {
    let report: Value =
        serde_json::from_slice(&fs::read(fixtures("expected").join("images.report.json")).unwrap())
            .unwrap();
    let flagged: Vec<u64> = report["notices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|notice| notice["code"] == "image.crop_output_changes")
        .map(|notice| notice["element"].as_u64().unwrap())
        .collect();
    let input = print_input("images");
    let flagged: Vec<&str> = flagged
        .iter()
        .map(|index| element_id(&input.elements[*index as usize]))
        .collect();
    assert_eq!(flagged, ["crop-1200", "crop-whole-1200"]);

    let document = projected("images", &thermal());
    // The 1,200 by 4 pixel image: x 200 and width 500 in permille are
    // pixels 240 to 840, and the whole crop is the whole image, where v5
    // showed pixels 200 to 700 and 0 to 1,000.
    assert_eq!(
        crop_values(crop_of(&document, "crop-1200")),
        Some([240, 0, 600, 4])
    );
    assert_eq!(
        crop_values(crop_of(&document, "crop-whole-1200")),
        Some([0, 0, 1200, 4])
    );
    // The 1,000 by 8 pixel image shows the same pixels as in v5.
    assert_eq!(
        crop_values(crop_of(&document, "crop-1000")),
        Some([200, 0, 500, 8])
    );

    let mut expected = input.clone();
    for element in &mut expected.elements {
        if let Element::Image { common, crop, .. } = element {
            match common.id.as_str() {
                "crop-1200" => *crop = crop_of(&document, "crop-1200"),
                "crop-whole-1200" => *crop = crop_of(&document, "crop-whole-1200"),
                _ => {}
            }
        }
    }
    let raster = raster_record("images", &document);
    assert_eq!(raster, raster_record("images, permille crops", &expected));
    assert_eq!(raster, v6_raster("images"));
    assert_eq!(raster_record("images", &input), record("images")["editor"]);
    assert_ne!(raster, record("images")["editor"]);
}

#[test]
fn image_crop_small_prints_the_cropped_quarter_in_its_record() {
    let document = projected("image-crop-small", &thermal());
    // 250 to 750 permille of the 40 by 30 pixel image, the quarter in its
    // middle, which v5 read as pixels past the image.
    assert_eq!(
        crop_values(crop_of(&document, "crop-small")),
        Some([10, 8, 20, 15])
    );
    assert_eq!(
        record("image-crop-small")["editor"]["error"],
        "canvas is too large"
    );
    assert_eq!(
        raster_record("image-crop-small", &document),
        v6_raster("image-crop-small")
    );
}

/// A package's `document.json` holds no `dataBase64`: its resources are in
/// the engine's store by hash (story E2-35). The projection then writes
/// each of the document's resources with an empty `dataBase64`, reads only a
/// cropped image's header from the store, carries the drawings it makes
/// itself, and the page prints the same dots.
#[test]
fn a_document_without_its_data_prints_the_same_from_the_store() {
    for name in &corpus() {
        let name = name.as_str();
        let document = golden(name);
        let mut package = document.clone();
        let mut store = ResourceStore::new();
        for resource in &mut package.resources {
            let data = resource.data_base64.take().unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .unwrap();
            store
                .put(
                    resource.sha256.as_str(),
                    resource.media_type.as_str(),
                    bytes,
                )
                .unwrap();
        }
        let flat = project_golden(&document, &thermal()).unwrap();
        // Without the store, a cropped image's size cannot be read.
        let without = project_golden(&package, &thermal());
        let cropped = serde_json::to_value(&document).unwrap()["pages"][0]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|element| element.get("crop").is_some());
        assert_eq!(
            cropped,
            ["images", "image-crop-small"].contains(&name),
            "{name}"
        );
        if cropped {
            assert_eq!(
                without.unwrap_err().code,
                ProjectErrorCode::ResourceMissing,
                "{name}"
            );
        } else {
            assert!(without.is_ok(), "{name}");
        }
        let options = ProjectOptions {
            store: Some(&store),
            ..thermal()
        };
        let mut stored = project_golden(&package, &options).unwrap();
        let held: BTreeSet<&str> = document
            .resources
            .iter()
            .map(|resource| resource.sha256.as_str())
            .collect();
        for resource in &stored.resources {
            if held.contains(resource.sha256.as_str()) {
                assert!(
                    resource.data_base64.is_empty() && resource.reads_store(),
                    "{name}"
                );
            } else {
                assert_eq!(resource.media_type, "image/svg+xml", "{name}");
                assert!(!resource.data_base64.is_empty(), "{name}");
            }
        }
        stored.resolve_resources(&store).unwrap();
        assert_eq!(
            raster_record(name, &stored),
            raster_record(name, &flat),
            "{name}"
        );
    }
}

/// Story E3-02: the goldens whose record lists editor drawings print their
/// record's raster too: `editor`, or `v6` for `elements` (story E3-52).
#[test]
fn each_golden_with_an_editor_drawing_prints_its_record_raster() {
    for name in WITH_DRAWINGS {
        let expected = if V6_RECORDS.contains(&name) {
            v6_raster(name)
        } else {
            record(name)["editor"].clone()
        };
        let document = projected(name, &thermal());
        assert_eq!(raster_record(name, &document), expected, "{name}");
    }
}

/// The text of a resource of the document, an SVG.
fn svg_text(document: &Document, id: &str) -> String {
    let resource = document
        .resources
        .iter()
        .find(|resource| resource.id == id)
        .unwrap_or_else(|| panic!("no resource {id}"));
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&resource.data_base64)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

/// An editor drawing as the projection writes it: the editor wrote `black`
/// for a colour it did not have, which v6 holds as `#000000`.
fn as_projected(editor: &str) -> String {
    editor.replace("=\"black\"", "=\"#000000\"")
}

/// The elements of the document drawn as an SVG the projection or the
/// editor made, by id, with the drawing's text: the editor names its
/// drawings `thermal-svg-<id>`, the projection by hash, after the
/// document's resources.
fn drawn_elements(document: &Document, own: &BTreeSet<&str>) -> BTreeMap<String, String> {
    document
        .elements
        .iter()
        .filter_map(|element| match element {
            Element::Svg { common, resource } if !own.contains(resource.as_str()) => {
                Some((common.id.clone(), svg_text(document, resource)))
            }
            _ => None,
        })
        .collect()
}

/// Every editor drawing of the corpus is the SVG the editor sends to print,
/// byte for byte but for the colours the editor named `black`, on the
/// element of the same id: the shapes in both forms, as the record lists
/// them (`saved file and print`), the fitted QR codes in the print form
/// only (`print only`).
#[test]
fn each_drawing_is_the_svg_the_editor_sends_to_print() {
    let mut drawn = 0;
    for name in corpus() {
        let document = golden(&name);
        let own: BTreeSet<&str> = document
            .resources
            .iter()
            .map(|resource| resource.sha256.as_str())
            .collect();
        let input = print_input(&name);
        let editor: BTreeMap<String, String> = drawn_elements(&input, &BTreeSet::new())
            .into_iter()
            .filter(|(id, _)| {
                input
                    .resources
                    .iter()
                    .any(|resource| resource.id == format!("thermal-svg-{id}"))
            })
            .map(|(id, text)| (id, as_projected(&text)))
            .collect();
        let ids: BTreeSet<String> = editor.keys().cloned().collect();
        assert_eq!(ids, drawings(&name), "{name}");
        let printed = drawn_elements(&projected(&name, &thermal()), &own);
        assert_eq!(
            printed.keys().collect::<Vec<_>>(),
            editor.keys().collect::<Vec<_>>(),
            "{name}"
        );
        for (id, text) in &printed {
            assert_eq!(text, &editor[id], "{name}: {id}");
        }
        drawn += printed.len();

        let saved: BTreeSet<String> = record(&name)["editorDrawings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|drawing| drawing["drawnIn"] == "saved file and print")
            .map(|drawing| drawing["id"].as_str().unwrap().to_owned())
            .collect();
        let agent = drawn_elements(&projected(&name, &agent()), &own);
        let expected: BTreeMap<String, String> = editor
            .into_iter()
            .filter(|(id, _)| saved.contains(id))
            .collect();
        assert_eq!(agent, expected, "{name}");
    }
    assert_eq!(drawn, 30);
}

/// What the renderer reads of an element, as it reads it, with resources
/// named by their key (see [`keys`]): every field of a text, a barcode or a native QR
/// code; a shape's fill and outline as `parts` draws them (black for no
/// colour; an outline on a filled shape only when it names a colour); the
/// common fields with no constraints read as `preserveAspect: false` and no
/// zone. Crops are left to the raster tests above; a group's box, at 0, 0
/// and unrotated, places nothing.
fn read_as_drawn(element: &Element, keys: &BTreeMap<&str, String>) -> Value {
    let hash = |id: &String| keys.get(id.as_str()).map_or("missing", String::as_str);
    let ink = |colour: &Option<String>| colour.clone().unwrap_or_else(|| "#000000".into());
    let common = common(element);
    let mut value = json!({
        "id": common.id,
        "visible": common.visible,
        "locked": common.locked,
        "groupId": common.group_id,
        "opacityPermille": common.opacity_permille.unwrap_or(1000),
        "preserveAspect": common.constraints.as_ref().is_some_and(|c| c.preserve_aspect),
        "zone": common.constraints.as_ref().and_then(|c| c.zone.clone()),
    });
    if !matches!(element, Element::Group { .. }) {
        value["transform"] = serde_json::to_value(&common.transform).unwrap();
    }
    let kind = match element {
        Element::Text {
            font_resource,
            runs,
            ..
        } => {
            let mut text = serde_json::to_value(element).unwrap();
            for field in ["id", "transform", "zOrder", "visible", "locked", "groupId"] {
                text.as_object_mut().unwrap().remove(field);
            }
            for field in ["constraints", "opacityPermille"] {
                text.as_object_mut().unwrap().remove(field);
            }
            let own = json!(font_resource.as_ref().map(hash));
            text["fontResource"] = own.clone();
            if let Some(runs) = runs {
                for (run, written) in runs.iter().zip(text["runs"].as_array_mut().unwrap()) {
                    // A run that names the text's own face draws as one
                    // that names none.
                    let face = run
                        .font_resource
                        .as_ref()
                        .map(|face| json!(face.as_ref().map(hash)));
                    let written = written.as_object_mut().unwrap();
                    match face {
                        Some(face) if face != own => {
                            written.insert("fontResource".into(), face);
                        }
                        _ => {
                            written.remove("fontResource");
                        }
                    }
                }
            }
            text
        }
        Element::Image { resource, .. } => json!({"type": "image", "resource": hash(resource)}),
        Element::Svg { resource, .. } => json!({"type": "svg", "resource": hash(resource)}),
        Element::Line {
            stroke_width,
            stroke_color,
            ..
        } => json!({"type": "line", "width": stroke_width, "ink": ink(stroke_color)}),
        Element::Rectangle {
            stroke_width,
            fill,
            fill_color,
            stroke_color,
            ..
        }
        | Element::Ellipse {
            stroke_width,
            fill,
            fill_color,
            stroke_color,
            ..
        }
        | Element::Triangle {
            stroke_width,
            fill,
            fill_color,
            stroke_color,
            ..
        } => {
            let outline = (!*fill || stroke_color.is_some()) && *stroke_width > 0;
            json!({
                "type": serde_json::to_value(element).unwrap()["type"],
                "fill": fill.then(|| ink(fill_color)),
                "outline": outline.then(|| json!([stroke_width, ink(stroke_color)])),
            })
        }
        Element::Barcode { .. } | Element::QrCode { .. } => {
            let mut code = serde_json::to_value(element).unwrap();
            for field in [
                "id",
                "transform",
                "zOrder",
                "visible",
                "locked",
                "groupId",
                "constraints",
                "opacityPermille",
            ] {
                code.as_object_mut().unwrap().remove(field);
            }
            code
        }
        Element::Group { children, .. } => json!({"type": "group", "children": children}),
    };
    value["kind"] = kind;
    value
}

/// Story E3-52: gives each line of `input` that the SDK drew along its box's
/// diagonal, a box with a height, the box of the same line of `projected`,
/// after checking that it is that diagonal: a box of no height (1 or 2 µm)
/// about the same centre, the diagonal's length to a micrometre, turned by
/// the box's rotation and the diagonal's angle to a millidegree. The editor
/// reads the line so, and sends it so to print once it is edited;
/// `tests/pages.rs` holds the converter's arithmetic to the editor's.
fn as_read(name: &str, projected: &Document, input: &mut Document) {
    let boxes: BTreeMap<String, Transform> = projected
        .elements
        .iter()
        .map(|element| {
            (
                element_id(element).to_owned(),
                common(element).transform.clone(),
            )
        })
        .collect();
    for element in &mut input.elements {
        let Element::Line { common, .. } = element else {
            continue;
        };
        let file = &common.transform;
        if file.height <= 2 {
            continue;
        }
        let read = &boxes[&common.id];
        let (w, h) = (file.width as f64, file.height as f64);
        let degrees = h.atan2(w).to_degrees() + f64::from(file.rotation_millidegrees) / 1000.0;
        assert!(read.height <= 2, "{name}: {}", common.id);
        assert_eq!(
            (2 * read.x + read.width, 2 * read.y + read.height),
            (2 * file.x + file.width, 2 * file.y + file.height),
            "{name}: {}",
            common.id
        );
        assert!(
            (read.width as f64 - w.hypot(h)).abs() <= 1.0,
            "{name}: {}",
            common.id
        );
        assert!(
            (f64::from(read.rotation_millidegrees) / 1000.0 - degrees).abs() <= 0.001,
            "{name}: {}",
            common.id
        );
        common.transform = read.clone();
    }
}

/// Gives the projected elements the ids the editor sent: the converter
/// replaces a v5 id that does not match the v6 pattern with `v5-` and a
/// hash, and keeps the order in which the elements paint.
fn rename(projected: &mut Document, input: &Document) {
    let (ours, theirs) = (paint_order(projected), paint_order(input));
    assert_eq!(ours.len(), theirs.len());
    let renamed: BTreeMap<String, String> = ours
        .into_iter()
        .zip(theirs)
        .filter(|(ours, theirs)| ours != theirs)
        .inspect(|(ours, _)| assert!(ours.starts_with("v5-"), "{ours}"))
        .collect();
    let new = |id: &mut String| {
        if let Some(theirs) = renamed.get(id) {
            id.clone_from(theirs);
        }
    };
    for element in &mut projected.elements {
        let common = common_mut(element);
        new(&mut common.id);
        if let Some(group) = &mut common.group_id {
            new(group);
        }
        if let Element::Group { children, .. } = element {
            children.iter_mut().for_each(new);
        }
    }
    if let Some(Value::Object(images)) = projected.extensions.get_mut("makersbrain.render:images") {
        *images = std::mem::take(images)
            .into_iter()
            .map(|(mut id, value)| {
                new(&mut id);
                (id, value)
            })
            .collect();
    }
}

fn common_mut(element: &mut Element) -> &mut Common {
    match element {
        Element::Text { common, .. }
        | Element::Image { common, .. }
        | Element::Svg { common, .. }
        | Element::Line { common, .. }
        | Element::Rectangle { common, .. }
        | Element::Ellipse { common, .. }
        | Element::Triangle { common, .. }
        | Element::Barcode { common, .. }
        | Element::QrCode { common, .. }
        | Element::Group { common, .. } => common,
    }
}

/// The ids in the order the renderer paints them: a stable sort by `zOrder`.
fn paint_order(document: &Document) -> Vec<String> {
    let mut elements: Vec<&Element> = document.elements.iter().collect();
    elements.sort_by_key(|element| common(element).z_order);
    elements
        .iter()
        .map(|element| element_id(element).to_owned())
        .collect()
}

/// What names each resource of the document as the renderer reads it: an
/// SVG's text, with the editor's `black` read as the projection writes it
/// (see [`as_projected`]), and any other resource's hash.
fn keys(document: &Document) -> BTreeMap<&str, String> {
    document
        .resources
        .iter()
        .map(|resource| {
            let key = if resource.media_type == "image/svg+xml" {
                as_projected(&svg_text(document, &resource.id))
            } else {
                resource.sha256.clone()
            };
            (resource.id.as_str(), key)
        })
        .collect()
}

/// Every corpus golden projects to what the editor sends to print
/// (`<name>.thermal-input.json`) in every field the renderer reads, its
/// drawings included, with the ids the converter replaced given back (see
/// [`rename`]) and without the empty groups it dropped.
/// The media's orientation, which the renderer never reads and v6 does not
/// hold, is the one field that may differ, and does for `example-label` and
/// `product-label`, 30 by 20 mm and saved as portrait. Crops are held to
/// the rasters above, and so is the box of a line the SDK drew along its
/// box's diagonal, which v6 holds as that diagonal (story E3-52, see
/// [`as_read`]).
#[test]
fn the_projection_writes_what_the_editor_sends_to_print() {
    for name in corpus() {
        let document = golden(&name);
        let projected =
            project_golden(&document, &thermal()).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_drawn_as(&name, projected, print_input(&name));
    }
}

/// Holds `projected`, a golden's page projected onto v5, to `input`, what
/// the editor sends for the file, in every field the renderer reads (see
/// [`the_projection_writes_what_the_editor_sends_to_print`]).
fn assert_drawn_as(name: &str, mut projected: Document, mut input: Document) {
    // The converter drops a group without children (`group.empty_dropped`),
    // which draws nothing.
    let left_out: BTreeSet<String> = input
        .elements
        .iter()
        .filter(|element| matches!(element, Element::Group { children, .. } if children.is_empty()))
        .map(|element| element_id(element).to_owned())
        .collect();
    input
        .elements
        .retain(|element| !left_out.contains(element_id(element)));
    for element in &mut input.elements {
        if let Element::Group { children, .. } = element {
            children.retain(|child| !left_out.contains(child));
        }
    }

    rename(&mut projected, &input);
    as_read(name, &projected, &mut input);
    assert_eq!(paint_order(&projected), paint_order(&input), "{name}");
    let (ours, theirs) = (keys(&projected), keys(&input));
    let by_id: BTreeMap<&str, &Element> = input
        .elements
        .iter()
        .map(|element| (element_id(element), element))
        .collect();
    for element in &projected.elements {
        let id = element_id(element);
        assert_eq!(
            read_as_drawn(element, &ours),
            read_as_drawn(by_id[id], &theirs),
            "{name}: element {id}"
        );
    }

    let media = |document: &Document| {
        let mut value = serde_json::to_value(&document.media).unwrap();
        value.as_object_mut().unwrap().remove("orientation");
        value
    };
    assert_eq!(media(&projected), media(&input), "{name}");
    for key in ["makersbrain.render:dither", "makersbrain.render:images"] {
        assert_eq!(
            projected.extensions.get(key),
            input.extensions.get(key),
            "{name}: {key}"
        );
    }
    // The resources the page uses, each once by its key, with the
    // editor's media type.
    let used: BTreeSet<(&str, &str)> = projected
        .resources
        .iter()
        .map(|resource| {
            (
                ours[resource.id.as_str()].as_str(),
                resource.media_type.as_str(),
            )
        })
        .collect();
    let sent: BTreeSet<(&str, &str)> = input
        .resources
        .iter()
        .map(|resource| {
            (
                theirs[resource.id.as_str()].as_str(),
                resource.media_type.as_str(),
            )
        })
        .collect();
    assert!(used.is_subset(&sent), "{name}");
    assert_eq!(used.len(), projected.resources.len(), "{name}");
    assert!(
        projected
            .resources
            .iter()
            .all(|resource| resource.id == resource.sha256),
        "{name}"
    );
    // The fields; v6 derived columns have no label of their own.
    let keys = |document: &Document| -> Vec<String> {
        document
            .fields
            .iter()
            .map(|field| field.key.clone())
            .collect()
    };
    assert_eq!(keys(&projected), keys(&input), "{name}");
    // The title, which the converter cuts at 256 characters.
    assert!(input.name.starts_with(&projected.name), "{name}");
}

/// The two known files that today's editor does not save as they are: it
/// opens an image or text without a dither with the `auto` dither it prints
/// with, so what it sends for them is not the committed file but what it
/// sends to print, which prints the record's `editor` raster, not `saved`
/// (mb-studio's `tools/convert-v5-corpus/check.ts`, `FIRST_SAVE_CHANGES` and
/// `STORED_ADDITIONS`).
const OPENED_WITH_AUTO_DITHER: [&str; 2] = ["product-label", "sdk-v5-text"];

/// A document as JSON without the editor's state, which v6 does not hold.
fn without_editor_state(mut document: Value) -> Value {
    document["extensions"]
        .as_object_mut()
        .unwrap()
        .remove("makersbrain.editor:state");
    document
}

/// What the editor sends the local agent and the cloud for the file, as JSON
/// without its editor state: `toSdkDocument` of the document it opens the
/// file as (story E3-06). `toSdkDocument` and `toThermalDocument` differ only
/// in a visible QR code fitted to its box, which the print form draws
/// (`print only` in the record) and `toSdkDocument` writes as the native QR
/// code the file holds; mb-studio's `check:v5-corpus` holds
/// `<name>.thermal-input.json` to `toThermalDocument` byte for byte. So this
/// is that file with each such drawing given back as the file's QR code of
/// the same id, and without its drawing's resource.
fn sdk_input(name: &str) -> Value {
    let path = fixtures("v5").join(format!("{name}.thermal-input.json"));
    let mut input: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let file: Value = serde_json::from_slice(&support::corpus_file(name)).unwrap();
    let print_only: BTreeSet<String> = record(name)["editorDrawings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|drawing| drawing["drawnIn"] == "print only")
        .map(|drawing| drawing["id"].as_str().unwrap().to_owned())
        .collect();
    let mut dropped = BTreeSet::new();
    for element in input["elements"].as_array_mut().unwrap() {
        if print_only.contains(element["id"].as_str().unwrap()) {
            dropped.insert(element["resource"].as_str().unwrap().to_owned());
            *element = file["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|native| native["id"] == element["id"])
                .unwrap()
                .clone();
            assert_eq!(element["type"], "qr-code", "{name}");
        }
    }
    assert_eq!(dropped.len(), print_only.len(), "{name}");
    input["resources"]
        .as_array_mut()
        .unwrap()
        .retain(|resource| !dropped.contains(resource["id"].as_str().unwrap()));
    without_editor_state(input)
}

/// The v5 documents `projectForPrint` returns for a golden through its
/// thermal profile, without a record, within `limits`.
fn print_form(document: &[u8], profile: &str) -> String {
    mb_studio_wasm::project_for_print_json(document, profile, "{}")
        .unwrap_or_else(|error| panic!("{profile}: {}", error.text()))
}

/// Story E3-06: for each golden, the v5 document `projectForPrint` returns
/// (the projection with `thermal` off, every resource's data written) is what
/// the editor sends the local agent and the cloud for the file (see
/// [`sdk_input`]), in every field the renderer reads, as
/// [`the_projection_writes_what_the_editor_sends_to_print`] compares the
/// print form, apart from the editor's state and resource ids, which become
/// hashes. Both print the record's `saved` raster, but for the two known
/// files that the editor opens with the `auto` dither
/// ([`OPENED_WITH_AUTO_DITHER`]), whose form prints the `editor` raster, and
/// for the five goldens whose record has a `v6` raster ([`V6_RECORDS`]):
/// the projection prints the crops of two as v6 reads them, and the line of
/// three as v6 reads it, the form the editor sends with that line read so
/// (see [`as_read`]). A document whose data is in the store gives the same
/// text.
#[test]
fn the_print_form_writes_what_the_editor_sends_the_agent() {
    for name in corpus() {
        let reference = sdk_input(&name);
        // The derivation gives the file itself wherever the editor saves it
        // as it is.
        let file =
            without_editor_state(serde_json::from_slice(&support::corpus_file(&name)).unwrap());
        assert_eq!(
            reference == file,
            !OPENED_WITH_AUTO_DITHER.contains(&name.as_str()),
            "{name}"
        );
        let path = fixtures("expected").join(format!("{name}.mbs.json"));
        let bytes = fs::read(&path).unwrap();
        let document = golden(&name);
        let profile = document.outputs[0].id.as_str();
        let text = print_form(&bytes, profile);
        let job: Value = serde_json::from_str(&text).unwrap();
        let [entry] = job.as_array().unwrap().as_slice() else {
            panic!("{name}: {text:.200}");
        };
        assert_eq!(
            entry.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["document", "page"],
            "{name}"
        );
        assert_eq!(entry["page"], document.pages[0].id.as_str(), "{name}");
        let printed = Document::from_json(&entry["document"].to_string()).unwrap();
        printed.validate().unwrap();
        assert!(
            printed
                .resources
                .iter()
                .all(|resource| !resource.data_base64.is_empty()),
            "{name}"
        );
        // The projection with `thermal` off, as it is.
        let mut agent_form = projected(&name, &agent());
        agent_form.embed_stored_resources();
        assert_eq!(
            serde_json::to_value(&printed).unwrap(),
            serde_json::to_value(&agent_form).unwrap(),
            "{name}"
        );

        let input = Document::from_json(&reference.to_string()).unwrap();
        let record = record(&name);
        // A line the SDK drew along its box's diagonal prints as v6 reads
        // it, the input's own form with the line so (story E3-52).
        let mut read = input.clone();
        as_read(&name, &printed, &mut read);
        let expected = if name.starts_with("image") && V6_RECORDS.contains(&name.as_str()) {
            v6_raster(&name)
        } else {
            raster_record(&name, &read)
        };
        assert_eq!(raster_record(&name, &printed), expected, "{name}");
        if V6_RECORDS.contains(&name.as_str()) {
            assert_ne!(expected, raster_record(&name, &input), "{name}");
        }
        let form = if OPENED_WITH_AUTO_DITHER.contains(&name.as_str()) {
            "editor"
        } else {
            "saved"
        };
        assert_eq!(raster_record(&name, &input), record[form], "{name}");
        assert_drawn_as(&name, printed, input);

        // The same document with its data in the store.
        let mut value: Value = serde_json::from_slice(&bytes).unwrap();
        let resources = value.get_mut("resources").and_then(Value::as_array_mut);
        for resource in resources.into_iter().flatten() {
            let data = resource
                .as_object_mut()
                .unwrap()
                .remove("dataBase64")
                .unwrap();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data.as_str().unwrap())
                .unwrap();
            mb_studio_wasm::put_resource(
                resource["sha256"].as_str().unwrap(),
                resource["mediaType"].as_str().unwrap(),
                bytes,
            )
            .unwrap();
        }
        let stored = serde_json::to_vec(&value).unwrap();
        assert_eq!(print_form(&stored, profile), text, "{name}");
    }
}

/// Story E3-52: files mb-studio saved after moving a thin drawn line a
/// millimetre right, `fixtures/edited-lines`: the editor state holds the
/// line with no height, `{3, 7.999, 12, 0.002}` mm, and the file draws it in
/// a box as tall as its outline about the line, 0.1 to 0.3 mm, declaring a
/// drawing no wider than a 96 dpi pixel 8 times its size. The converter
/// reads the line as the editor does (`drawnLineBox`), in the box of no
/// height through the middle of its drawing's box, which the projection
/// draws in that box again (`line_box`, `line_scale`). So the converted file
/// prints what the editor printed, dot for dot, at 203 dpi: the rows of
/// each outline, whole.
#[test]
fn a_thin_drawn_line_the_editor_saved_prints_the_same_in_v6() {
    let options = convert_v5::Options {
        converted_at: Some("2026-12-21T12:00:00Z".parse().unwrap()),
        ..convert_v5::Options::default()
    };
    let rows = |document: &Document| {
        let raster = mb_studio_render::v5::render::render(
            document,
            mb_studio_render::v5::render::options_for_document(document),
        )
        .unwrap();
        let width = raster.width as usize;
        let inked: Vec<(usize, usize)> = raster
            .pixels
            .chunks(width)
            .enumerate()
            .map(|(row, pixels)| (row, pixels.iter().filter(|&&pixel| pixel == 1).count()))
            .filter(|&(_, dots)| dots > 0)
            .collect();
        (raster.pixels, inked)
    };
    for (name, expected) in [
        ("w100-dashed", vec![(64, 62)]),
        ("w150-round", vec![(64, 96)]),
        ("w200-dotted", vec![(63, 30), (64, 27)]),
        ("w300-dashed", vec![(63, 65), (64, 61)]),
    ] {
        let path = fixtures("edited-lines").join(format!("{name}.mbs.json"));
        let text = fs::read_to_string(&path).unwrap();
        let conversion = convert_v5::convert(text.as_bytes(), &options)
            .unwrap_or_else(|refusal| panic!("{name}: {refusal}"));
        let bytes = conversion.document_json();
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value["pages"][0]["elements"][0]["transform"],
            json!({"x": 3000, "y": 7999, "width": 12000, "height": 2, "rotation": 0}),
            "{name}"
        );
        let document = mb_studio_render::model::validate(
            bytes,
            mb_studio_render::model::Container::Flat,
            &mb_studio_render::model::DocumentLimits::default(),
        )
        .unwrap_or_else(|errors| panic!("{name}: {errors:?}"));
        let projected = project_golden(&document, &thermal()).unwrap();
        let (printed, inked) = rows(&projected);
        let (editor, _) = rows(&Document::from_json(&text).unwrap());
        assert!(printed == editor, "{name} prints other dots in v6");
        assert_eq!(inked, expected, "{name}");
    }
}
