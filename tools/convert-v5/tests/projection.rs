// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-01: `mb_studio_render::project`, the projection of a v6 page onto
//! the v5 document today's renderer draws, held to the thermal records of the
//! corpus (`tests/thermal_records.rs`). Each converted golden,
//! `fixtures/expected/<name>.mbs.json` (the four of the repository's
//! `fixtures/v6/converted/` are copies of four of them), is projected for its
//! thermal profile in the form the editor prints, and rendered as the records
//! were made.
//!
//! The goldens whose record lists no editor drawing print their record's
//! `editor` raster, but the two whose record has a `v6` raster, which they
//! print instead: `image-crop-small`, and `images`, the editor's dots with
//! its two crops of a 1,200-pixel image read in permille (E1 question 4).
//! The seven with editor drawings are refused until story E3-02 draws them.
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use base64::Engine as _;
use mb_studio_render::model::StudioDocument;
use mb_studio_render::project::{ProjectErrorCode, ProjectOptions};
use mb_studio_render::store::ResourceStore;
use mb_studio_render::v5::Document;
use mb_studio_render::v5::document::{Bounds, Common, Element, Resource};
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
/// their `editor` raster on purpose (E1 question 4).
const V6_RECORDS: [&str; 2] = ["image-crop-small", "images"];

/// A record's `v6` raster without its reason, which must start with the
/// decision it follows.
fn v6_raster(name: &str) -> Value {
    let mut v6 = record(name)["v6"].clone();
    let reason = v6.as_object_mut().unwrap().remove("reason").unwrap();
    assert!(
        reason.as_str().unwrap().starts_with("E1 question 4: "),
        "{name}"
    );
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
/// each resource with an empty `dataBase64`, reads only a cropped image's
/// header from the store, and the page prints the same dots.
#[test]
fn a_document_without_its_data_prints_the_same_from_the_store() {
    for name in WITHOUT_DRAWINGS.iter().chain(&["image-crop-small"]) {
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
            ["images", "image-crop-small"].contains(name),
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
        assert!(
            stored
                .resources
                .iter()
                .all(|resource| resource.data_base64.is_empty() && resource.reads_store()),
            "{name}"
        );
        stored.resolve_resources(&store).unwrap();
        assert_eq!(
            raster_record(name, &stored),
            raster_record(name, &flat),
            "{name}"
        );
    }
}

/// Until story E3-02, the first element the editor draws as an SVG is
/// refused with `project.unsupported` and its index. The form of the local
/// agent and the cloud keeps a fitted QR code native, so the goldens whose
/// only drawings are fitted QR codes project in that form.
#[test]
fn goldens_with_editor_drawings_are_refused_until_e3_02() {
    for name in WITH_DRAWINGS {
        let document = golden(name);
        let drawn = drawings(name);
        let first = document.pages[0]
            .elements
            .iter()
            .position(|element| drawn.contains(&element_id_v6(element)))
            .unwrap();
        let error = project_golden(&document, &thermal()).unwrap_err();
        assert_eq!(
            (error.code, error.page, error.element),
            (ProjectErrorCode::Unsupported, Some(0), Some(first)),
            "{name}"
        );
        let print_only = record(name)["editorDrawings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|drawing| drawing["drawnIn"] == "print only");
        let agent = project_golden(&document, &agent());
        if print_only {
            assert!(agent.is_ok(), "{name}");
        } else {
            assert_eq!(agent.unwrap_err(), error, "{name}");
        }
    }
}

fn element_id_v6(element: &mb_studio_render::model::Element) -> String {
    serde_json::to_value(element).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The golden without the elements the editor draws as an SVG, which E3-02
/// projects: dropped from the page and from their groups.
fn without_drawings(name: &str) -> StudioDocument {
    let drawn = drawings(name);
    let mut value = serde_json::to_value(golden(name)).unwrap();
    let elements = value["pages"][0]["elements"].as_array_mut().unwrap();
    elements.retain(|element| !drawn.contains(element["id"].as_str().unwrap()));
    for element in elements {
        if let Some(children) = element.get_mut("children").and_then(Value::as_array_mut) {
            children.retain(|child| !drawn.contains(child.as_str().unwrap()));
        }
    }
    serde_json::from_value(value).unwrap()
}

/// What the renderer reads of an element, as it reads it, with resources
/// named by their hash: every field of a text, a barcode or a native QR
/// code; a shape's fill and outline as `parts` draws them (black for no
/// colour; an outline on a filled shape only when it names a colour); the
/// common fields with no constraints read as `preserveAspect: false` and no
/// zone. Crops are left to the raster tests above; a group's box, at 0, 0
/// and unrotated, places nothing.
fn read_as_drawn(element: &Element, hashes: &BTreeMap<&str, &str>) -> Value {
    let hash = |id: &String| hashes.get(id.as_str()).copied().unwrap_or("missing");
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

fn hashes(resources: &[Resource]) -> BTreeMap<&str, &str> {
    resources
        .iter()
        .map(|resource| (resource.id.as_str(), resource.sha256.as_str()))
        .collect()
}

/// Every corpus golden, its drawings left out, projects to what the editor
/// sends to print (`<name>.thermal-input.json`) in every field the renderer
/// reads, with the ids the converter replaced given back (see [`rename`])
/// and without the empty groups it dropped.
/// The media's orientation, which the renderer never reads and v6 does not
/// hold, is the one field that may differ, and does for `example-label` and
/// `product-label`, 30 by 20 mm and saved as portrait. Crops are held to
/// the rasters above.
#[test]
fn the_projection_writes_what_the_editor_sends_to_print() {
    for name in corpus() {
        let drawn = drawings(&name);
        let document = without_drawings(&name);
        let mut projected =
            project_golden(&document, &thermal()).unwrap_or_else(|error| panic!("{name}: {error}"));
        let mut input = print_input(&name);
        // The converter drops a group without children (`group.empty_dropped`),
        // which draws nothing.
        let left_out: BTreeSet<String> = input
            .elements
            .iter()
            .filter(
                |element| matches!(element, Element::Group { children, .. } if children.is_empty()),
            )
            .map(|element| element_id(element).to_owned())
            .chain(drawn)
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
        assert_eq!(paint_order(&projected), paint_order(&input), "{name}");
        let (ours, theirs) = (hashes(&projected.resources), hashes(&input.resources));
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
        // The resources the page uses, each once by its hash, with the
        // editor's media type.
        let used: BTreeSet<(&str, &str)> = projected
            .resources
            .iter()
            .map(|resource| (resource.sha256.as_str(), resource.media_type.as_str()))
            .collect();
        let sent: BTreeSet<(&str, &str)> = input
            .resources
            .iter()
            .map(|resource| (resource.sha256.as_str(), resource.media_type.as_str()))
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
}
