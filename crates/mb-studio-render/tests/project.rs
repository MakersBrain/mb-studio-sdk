// SPDX-License-Identifier: AGPL-3.0-or-later
//! Stories E3-01 and E3-02: `project::project_page`, the projection of a v6
//! page onto the v5 document today's renderer draws. It never panics on a
//! valid v6 fixture, the converted labels print their thermal records, and
//! each rule of the module documentation holds on a small document, the
//! drawings of E3-02 among them. `tools/convert-v5/tests/projection.rs`
//! holds the projection to the whole corpus.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::project::{ProjectError, ProjectErrorCode, ProjectOptions, project_page};
use mb_studio_render::store::ResourceStore;
use mb_studio_render::v5::document::{
    Bounds, Common, Document, Element, FontStyle, HorizontalAlign, MediaShape, Orientation,
};
use mb_studio_render::v5::render;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn fixtures(folder: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/v6")
        .join(folder)
}

fn read_json(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn validated(value: Value) -> StudioDocument {
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// Every valid v6 fixture: `valid/`, the converted labels and the marked
/// document.
fn valid_fixtures() -> Vec<(String, StudioDocument)> {
    let mut files = Vec::new();
    for folder in ["valid", "converted", "marked"] {
        for entry in fs::read_dir(fixtures(folder)).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let document = match folder {
                "converted" if name.ends_with(".mbs.json") => true,
                "converted" => false,
                _ => name.ends_with(".json"),
            };
            if document {
                files.push((format!("{folder}/{name}"), path));
            }
        }
    }
    files.sort();
    assert_eq!(files.len(), 10, "{files:?}");
    files
        .into_iter()
        .map(|(name, path)| (name, validated(read_json(&path))))
        .collect()
}

/// The document as a package's `document.json` holds it, without
/// `dataBase64`, and the store that holds its resources.
fn in_store(document: &StudioDocument) -> (StudioDocument, ResourceStore) {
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
    (package, store)
}

fn raster(document: &Document) -> Value {
    let options = render::options_for_document(document);
    match render::render(document, options) {
        Ok(raster) => json!({
            "width": raster.width,
            "height": raster.height,
            "black": raster.pixels.iter().filter(|&&pixel| pixel == 1).count(),
            "sha256": format!("{:x}", Sha256::digest(raster.pack_msb().unwrap())),
        }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

/// A projected document either validates and renders, to a raster or to a
/// typed error, or the projection refused it with a typed error that names
/// the page, and the element when there is one.
#[test]
fn the_projection_never_panics_on_a_valid_fixture() {
    let mut projected = 0;
    let mut refused = 0;
    for (name, document) in valid_fixtures() {
        let (package, store) = in_store(&document);
        for (page_index, page) in document.pages.iter().enumerate() {
            for profile in &document.outputs {
                for thermal in [true, false] {
                    for dpi in [None, Some(96)] {
                        let flat = ProjectOptions {
                            dpi,
                            thermal,
                            store: None,
                        };
                        let stored = ProjectOptions {
                            store: Some(&store),
                            ..flat
                        };
                        let results = [
                            project_page(&document, &page.id, &profile.id, &flat),
                            project_page(&package, &page.id, &profile.id, &stored),
                        ];
                        let [first, second] = results;
                        let label = format!("{name} {} {} {thermal} {dpi:?}", page.id, profile.id);
                        match (first, second) {
                            (Ok(first), Ok(mut second)) => {
                                first
                                    .validate()
                                    .unwrap_or_else(|errors| panic!("{label}: {errors:?}"));
                                second.resolve_resources(&store).unwrap();
                                second.validate().unwrap();
                                if profile.dpi.is_some() {
                                    assert_eq!(raster(&first), raster(&second), "{label}");
                                }
                                projected += 1;
                            }
                            (Err(first), Err(second)) => {
                                assert_eq!(first, second, "{label}");
                                assert_eq!(first.page, Some(page_index), "{label}");
                                let elements = page.elements.len();
                                assert!(first.element.is_none_or(|i| i < elements), "{label}");
                                assert!(
                                    matches!(
                                        first.code,
                                        ProjectErrorCode::Unsupported
                                            | ProjectErrorCode::NoDpi
                                            | ProjectErrorCode::QrTooSmall
                                    ),
                                    "{label}: {first}"
                                );
                                assert_eq!(
                                    first.code == ProjectErrorCode::NoDpi,
                                    profile.dpi.is_none() && dpi.is_none(),
                                    "{label}"
                                );
                                refused += 1;
                            }
                            (first, second) => panic!("{label}: {first:?} {second:?}"),
                        }
                    }
                }
            }
        }
    }
    assert!(projected > 0 && refused > 0, "{projected} {refused}");
}

fn converted(name: &str) -> StudioDocument {
    validated(read_json(
        &fixtures("converted").join(format!("{name}.mbs.json")),
    ))
}

fn record(name: &str) -> Value {
    read_json(&fixtures("converted").join(format!("{name}.thermal.json")))
}

fn first_page(
    document: &StudioDocument,
    options: &ProjectOptions<'_>,
) -> Result<Document, ProjectError> {
    project_page(
        document,
        &document.pages[0].id,
        &document.outputs[0].id,
        options,
    )
}

const THERMAL: ProjectOptions<'static> = ProjectOptions {
    dpi: None,
    thermal: true,
    store: None,
};

/// The converted labels print, through the thermal profile the converter
/// wrote, the raster the editor printed: atelier-products with its fitted QR
/// code drawn as the editor draws it.
#[test]
fn converted_labels_print_their_editor_raster() {
    for name in [
        "atelier-products",
        "example-label",
        "product-label",
        "sdk-v5-text",
    ] {
        let record = record(name);
        assert_eq!(
            record["editorDrawings"] == json!([]),
            name != "atelier-products",
            "{name}"
        );
        let document = first_page(&converted(name), &THERMAL).unwrap();
        let mut expected = record["editor"].clone();
        let dither = expected.as_object_mut().unwrap().remove("dither").unwrap();
        assert_eq!(raster(&document), expected, "{name}");
        assert_eq!(
            format!("{:?}", render::options_for_document(&document).dither),
            dither.as_str().unwrap(),
            "{name}"
        );
    }
}

/// atelier-products prints its fitted QR code as an SVG drawing that keeps
/// its aspect and its opacity, which the page's resources carry after the
/// document's own; the form of the local agent and the cloud keeps it a
/// native code.
#[test]
fn a_fitted_qr_code_is_drawn_in_the_print_form_only() {
    let document = converted("atelier-products");
    let qr = document.pages[0]
        .elements
        .iter()
        .position(|element| serde_json::to_value(element).unwrap()["id"] == "qr")
        .unwrap();
    let printed = first_page(&document, &THERMAL).unwrap();
    let Element::Svg { common, resource } = &printed.elements[qr] else {
        panic!("{:?}", printed.elements[qr])
    };
    assert_eq!(common.id, "qr");
    assert!(common.constraints.as_ref().unwrap().preserve_aspect);
    let agent = first_page(&document, &ProjectOptions::default()).unwrap();
    let Element::QrCode { common: native, .. } = &agent.elements[qr] else {
        panic!()
    };
    assert_eq!(common.opacity_permille, native.opacity_permille);
    let drawing = printed.resources.last().unwrap();
    assert_eq!(
        (&drawing.id, &drawing.sha256, drawing.media_type.as_str()),
        (resource, resource, "image/svg+xml")
    );
    let svg = svg_text(&printed, resource);
    assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\""));
    assert_eq!(printed.resources.len(), agent.resources.len() + 1);
}

/// The text of the projected document's resource `id`, with its SHA-256
/// checked.
fn svg_text(document: &Document, id: &str) -> String {
    let resource = document
        .resources
        .iter()
        .find(|resource| resource.id == id)
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&resource.data_base64)
        .unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&bytes)), resource.sha256);
    String::from_utf8(bytes).unwrap()
}

/// The 8 by 8 pixel PNG of `valid/label-thermal.json`, as a resource.
fn logo() -> Value {
    read_json(&fixtures("valid").join("label-thermal.json"))["resources"][0].clone()
}

fn logo_hash() -> String {
    logo()["sha256"].as_str().unwrap().to_owned()
}

/// A 40 by 20 mm page with `elements`, one story of the built-in font and
/// one outline font, the logo, and a 203 dpi thermal profile; `change`
/// edits the document before it is validated.
fn document(elements: Value, change: impl FnOnce(&mut Value)) -> StudioDocument {
    let font = read_json(&fixtures("valid").join("price-tags-batch.json"));
    let mut value = json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "projection-test",
        "title": "Projection test",
        "createdAt": "2026-12-27T10:00:00Z",
        "modifiedAt": "2026-12-27T10:00:00Z",
        "pages": [{"id": "p1", "size": {"width": 40000, "height": 20000}, "elements": elements}],
        "stories": [{
            "id": "s1",
            "defaults": {"font": "builtin", "size": 3000},
            "text": "Hello"
        }],
        "fonts": [
            {"id": "builtin", "family": "Built-in 8x8", "weight": 400, "style": "normal",
             "source": {"builtin": "bitmap-8x8"}},
            {"id": "outline", "family": "Outline", "weight": 400, "style": "normal",
             "source": {"resource": font["resources"][0]["sha256"]}}
        ],
        "resources": [logo(), font["resources"][0]],
        "swatches": [{"id": "ink", "name": "Ink", "color": "#1A2B3C"}],
        "outputs": [{
            "id": "o1", "name": "Thermal", "kind": "thermal", "colour": {"space": "mono"},
            "dpi": 203, "media": {"preset": "40x20"}, "printer": {"model": "m110"}
        }]
    });
    change(&mut value);
    // A story must be shown by one text frame.
    let shown = value["pages"][0]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .any(|element| element.get("story").is_some());
    if !shown {
        value["stories"] = json!([]);
    }
    validated(value)
}

fn box_at(x: i64) -> Value {
    json!({"x": x, "y": 1000, "width": 8000, "height": 6000})
}

fn project(document: &StudioDocument) -> Result<Document, ProjectError> {
    first_page(document, &THERMAL)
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

fn unsupported(element: usize) -> ProjectError {
    ProjectError {
        code: ProjectErrorCode::Unsupported,
        page: Some(0),
        element: Some(element),
        dots: None,
    }
}

#[test]
fn the_page_and_the_profile_must_be_in_the_document() {
    let document = document(json!([]), |_| {});
    let error = project_page(&document, "nope", "o1", &THERMAL).unwrap_err();
    assert_eq!(
        (error.code, error.page),
        (ProjectErrorCode::UnknownPage, None)
    );
    assert_eq!(
        error.to_string(),
        "project.unknown_page: The page is not in the document."
    );
    let error = project_page(&document, "p1", "nope", &THERMAL).unwrap_err();
    assert_eq!(
        (error.code, error.page),
        (ProjectErrorCode::UnknownProfile, Some(0))
    );
}

#[test]
fn the_media_comes_from_the_page_and_the_profile() {
    let document = document(json!([]), |value| {
        value["pages"][0]["trim"] = json!({"shape": "round"});
        value["pages"][0]["background"] = json!({"type": "solid", "color": "#FFEEDDCC"});
        value["pages"][0]["zones"] = json!([
            {"id": "a", "bounds": {"x": 0, "y": 0, "width": 20000, "height": 20000}},
            {"id": "b", "cloneOf": "a", "bounds": {"x": 20000, "y": 0, "width": 20000, "height": 20000}}
        ]);
        value["outputs"][0]["raster"] = json!({"dither": "atkinson", "threshold": 90});
        value["outputs"][0]["media"]["printableBounds"] =
            json!({"x": 1000, "y": 500, "width": 38000, "height": 19000});
        value["outputs"][0]["media"]["continuous"] = json!({"lengthMode": "fit-content"});
    });
    let projected = project(&document).unwrap();
    assert_eq!(projected.version, 5);
    assert_eq!(projected.name, "Projection test");
    let media = &projected.media;
    assert_eq!((media.width, media.height, media.dpi), (40000, 20000, 203));
    assert!(matches!(media.orientation, Orientation::Landscape));
    assert!(matches!(media.shape, MediaShape::Round));
    assert!(media.continuous);
    assert_eq!(media.background.as_deref(), Some("#ffeedd"));
    let bounds = media.printable_bounds;
    assert_eq!(
        [bounds.x, bounds.y, bounds.width, bounds.height],
        [1000, 500, 38000, 19000]
    );
    assert_eq!(media.zones.len(), 2);
    assert_eq!(media.zones[1].clone_of.as_deref(), Some("a"));
    assert_eq!(
        projected.extensions["makersbrain.render:dither"],
        json!({"algorithm": "atkinson", "threshold": 90})
    );
    projected.validate().unwrap();

    // Without them: the whole page, rectangular, fixed, portrait when not
    // wider than high, and `auto` at 128.
    let document = self::document(json!([]), |value| {
        value["pages"][0]["size"] = json!({"width": 20000, "height": 20000});
    });
    let projected = project(&document).unwrap();
    let media = &projected.media;
    assert!(matches!(media.orientation, Orientation::Portrait));
    assert!(matches!(media.shape, MediaShape::Rectangle));
    assert!(!media.continuous);
    assert_eq!(media.background, None);
    let bounds = media.printable_bounds;
    assert_eq!(
        [bounds.x, bounds.y, bounds.width, bounds.height],
        [0, 0, 20000, 20000]
    );
    assert_eq!(
        projected.extensions["makersbrain.render:dither"],
        json!({"algorithm": "auto", "threshold": 128})
    );
}

#[test]
fn a_profile_without_dpi_takes_the_option() {
    let document = document(json!([]), |value| {
        value["outputs"][0] =
            json!({"id": "o1", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}});
    });
    assert_eq!(
        project(&document).unwrap_err().code,
        ProjectErrorCode::NoDpi
    );
    let options = ProjectOptions {
        dpi: Some(300),
        ..THERMAL
    };
    assert_eq!(first_page(&document, &options).unwrap().media.dpi, 300);
    // A profile's own dpi wins.
    let document = self::document(json!([]), |_| {});
    assert_eq!(first_page(&document, &options).unwrap().media.dpi, 203);
}

#[test]
fn a_gradient_background_is_refused() {
    let document = document(json!([]), |value| {
        value["pages"][0]["background"] = json!({"type": "linear", "angle": 0, "stops": [
            {"offset": 0, "color": "#000000"}, {"offset": 1000, "color": "#FFFFFF"}
        ]});
    });
    let error = project(&document).unwrap_err();
    assert_eq!(
        (error.code, error.page, error.element),
        (ProjectErrorCode::Unsupported, Some(0), None)
    );
}

#[test]
fn colours_are_lower_case_hex_without_alpha() {
    let document = document(
        json!([
            {"id": "swatch", "type": "rectangle", "transform": box_at(1000),
             "fill": {"type": "solid", "color": {"swatch": "ink"}}},
            {"id": "literal", "type": "line", "transform": box_at(10000),
             "stroke": {"paint": {"type": "solid", "color": "#AbCdEf80"}, "width": 300}}
        ]),
        |_| {},
    );
    let projected = project(&document).unwrap();
    let Element::Rectangle {
        fill,
        fill_color,
        stroke_width,
        stroke_color,
        common,
        ..
    } = &projected.elements[0]
    else {
        panic!()
    };
    assert!(*fill && common.visible);
    assert_eq!(fill_color.as_deref(), Some("#1a2b3c"));
    assert_eq!((*stroke_width, stroke_color.as_deref()), (0, None));
    let Element::Line {
        stroke_width,
        stroke_color,
        ..
    } = &projected.elements[1]
    else {
        panic!()
    };
    assert_eq!(
        (*stroke_width, stroke_color.as_deref()),
        (300, Some("#abcdef"))
    );
    projected.validate().unwrap();
}

#[test]
fn groups_are_written_as_the_editor_writes_them() {
    let document = document(
        json!([
            {"id": "child", "type": "rectangle", "transform": box_at(2000), "opacity": 400,
             "fill": {"type": "solid", "color": "#000000"},
             "constraints": {"zone": "z"}},
            {"id": "hidden", "type": "group", "visible": false, "locked": true,
             "transform": {"x": 1000, "y": 500, "width": 30000, "height": 9000, "rotation": 45000},
             "children": ["child"]},
            {"id": "outer", "type": "group",
             "transform": {"x": 1000, "y": 500, "width": 30000, "height": 9000},
             "children": ["hidden"], "constraints": {"preserveAspect": true}}
        ]),
        |value| {
            value["pages"][0]["zones"] =
                json!([{"id": "z", "bounds": {"x": 0, "y": 0, "width": 40000, "height": 20000}}]);
        },
    );
    let projected = project(&document).unwrap();
    let [child, hidden, outer] = &projected.elements[..] else {
        panic!()
    };
    let (child, hidden, outer) = (common(child), common(hidden), common(outer));
    assert_eq!((child.z_order, hidden.z_order, outer.z_order), (0, 1, 2));
    assert_eq!(child.group_id.as_deref(), Some("hidden"));
    assert_eq!(hidden.group_id.as_deref(), Some("outer"));
    assert_eq!(outer.group_id, None);
    // A hidden or locked group hides or locks what it holds.
    assert!(!child.visible && child.locked);
    assert!(!hidden.visible && hidden.locked);
    assert!(outer.visible && !outer.locked);
    // At 0, 0, unrotated: the children are placed on the page.
    let t = &hidden.transform;
    assert_eq!(
        [
            t.x,
            t.y,
            t.width,
            t.height,
            i64::from(t.rotation_millidegrees)
        ],
        [0, 0, 30000, 9000, 0]
    );
    assert_eq!(child.opacity_permille, Some(400));
    assert_eq!(hidden.opacity_permille, None);
    let constraints = child.constraints.as_ref().unwrap();
    assert!(!constraints.preserve_aspect);
    assert_eq!(constraints.zone.as_deref(), Some("z"));
    assert!(outer.constraints.as_ref().unwrap().preserve_aspect);
    assert!(hidden.constraints.is_none());
    assert!(matches!(
        &projected.elements[2],
        Element::Group { children, .. } if children == &["hidden"]
    ));
    projected.validate().unwrap();
}

#[test]
fn a_story_becomes_a_v5_text() {
    let document = document(
        json!([{"id": "t", "type": "text", "transform": box_at(1000), "story": "s1",
                "overflow": "shrink-to-fit", "verticalAlign": "bottom"}]),
        |value| {
            value["stories"][0] = json!({
                "id": "s1",
                "defaults": {"font": "outline", "size": 3000, "align": "right",
                             "color": {"swatch": "ink"}, "italic": true, "underline": false,
                             "letterSpacing": 0, "lineHeight": 1100},
                "paragraphs": [{"align": "right"}, {"lineHeight": 1100}],
                "text": "Hello\nyou",
                "runs": [
                    {"text": "Hello", "font": "outline"},
                    {"text": "\nyou", "font": "builtin", "size": 2000, "italic": false,
                     "underline": true, "letterSpacing": -100, "color": "#FF0000"}
                ]
            });
        },
    );
    let outline = document.fonts[1].source.clone();
    let outline = serde_json::to_value(outline).unwrap()["resource"]
        .as_str()
        .unwrap()
        .to_owned();
    let projected = project(&document).unwrap();
    let Element::Text {
        text,
        font_resource,
        font_size,
        horizontal_align,
        color,
        letter_spacing,
        line_height_permille,
        font_style,
        underline,
        runs,
        ..
    } = &projected.elements[0]
    else {
        panic!()
    };
    assert_eq!(text, "Hello\nyou");
    assert_eq!(font_resource.as_deref(), Some(outline.as_str()));
    assert_eq!(*font_size, 3000);
    assert!(matches!(horizontal_align, HorizontalAlign::Right));
    assert_eq!(color.as_deref(), Some("#1a2b3c"));
    assert_eq!(*letter_spacing, None);
    assert_eq!(*line_height_permille, Some(1100));
    assert!(matches!(font_style, Some(FontStyle::Italic)));
    assert_eq!(*underline, None);
    let runs = runs.as_ref().unwrap();
    // The first run's face is the story's, so it names none; the second
    // names the built-in face, null.
    assert_eq!(runs[0].font_resource, None);
    assert_eq!(runs[1].font_resource, Some(None));
    assert_eq!(runs[1].font_size, Some(2000));
    assert!(matches!(runs[1].font_style, Some(FontStyle::Normal)));
    assert_eq!(runs[1].underline, Some(true));
    assert_eq!(runs[1].letter_spacing, Some(-100));
    assert_eq!(runs[1].color.as_deref(), Some("#ff0000"));
    // The outline font is the one resource the page uses, by its hash; the
    // logo is not written.
    assert_eq!(projected.resources.len(), 1);
    assert_eq!(projected.resources[0].id, outline);
    assert_eq!(projected.resources[0].sha256, outline);
    projected.validate().unwrap();

    // A line height left out stays out: the v4 layout (E1 question 3).
    let document = self::document(
        json!([{"id": "t", "type": "text", "transform": box_at(1000), "story": "s1",
                "overflow": "word-wrap"}]),
        |_| {},
    );
    let projected = project(&document).unwrap();
    let Element::Text {
        font_resource,
        line_height_permille,
        runs,
        horizontal_align,
        ..
    } = &projected.elements[0]
    else {
        panic!()
    };
    assert_eq!(*font_resource, None);
    assert_eq!(*line_height_permille, None);
    assert!(runs.is_none());
    assert!(matches!(horizontal_align, HorizontalAlign::Left));
    assert!(projected.resources.is_empty());
}

#[test]
fn what_v5_cannot_set_is_refused() {
    let text = |change: &dyn Fn(&mut Value)| {
        let document = document(
            json!([
                {"id": "r", "type": "rectangle", "transform": box_at(1000),
                 "fill": {"type": "solid", "color": "#000000"}},
                {"id": "t", "type": "text", "transform": box_at(10000), "story": "s1",
                 "overflow": "word-wrap"}
            ]),
            change,
        );
        project(&document)
    };
    assert_eq!(
        text(&|value| value["pages"][0]["elements"][1]["inset"] = json!(500)).unwrap_err(),
        unsupported(1)
    );
    assert_eq!(
        text(&|value| value["stories"][0]["defaults"]["align"] = json!("justify")).unwrap_err(),
        unsupported(1)
    );
    assert_eq!(
        text(&|value| {
            value["stories"][0]["text"] = json!("One\nTwo");
            value["stories"][0]["paragraphs"] = json!([{}, {"align": "center"}]);
        })
        .unwrap_err(),
        unsupported(1)
    );
    assert_eq!(
        text(&|value| {
            value["stories"][0]["text"] = json!("One\nTwo");
            value["stories"][0]["paragraphs"] = json!([{"lineHeight": 1500}, {}]);
        })
        .unwrap_err(),
        unsupported(1)
    );
    // Paragraphs that repeat the defaults set nothing v5 cannot.
    assert!(
        text(&|value| {
            value["stories"][0]["text"] = json!("One\nTwo");
            value["stories"][0]["paragraphs"] = json!([{"align": "left"}, {}]);
        })
        .is_ok()
    );
}

fn solid() -> Value {
    json!({"type": "solid", "color": "#000000"})
}

/// A stroke 300 µm wide in black, with `extra` fields.
fn stroke(extra: Value) -> Value {
    let mut stroke = json!({"paint": {"type": "solid", "color": "#000000"}, "width": 300});
    stroke
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    stroke
}

/// A page with a native ellipse, then `shape` as the element `drawn`, 8 by
/// 6 mm at 10 mm.
fn with_shape(shape: Value) -> StudioDocument {
    let mut element = json!({"id": "drawn", "transform": box_at(10000)});
    element
        .as_object_mut()
        .unwrap()
        .extend(shape.as_object().unwrap().clone());
    let first =
        json!({"id": "first", "type": "ellipse", "transform": box_at(1000), "fill": solid()});
    document(json!([first, element]), |_| {})
}

/// Each kind of element the editor draws (`printsAsSvg`) becomes an SVG
/// element whose drawing, a resource after the document's own named by its
/// hash, carries the opacity; the shapes v5 draws stay native.
#[test]
fn what_the_editor_draws_becomes_an_svg_drawing() {
    let gradient = json!({"type": "radial", "stops": [
        {"offset": 0, "color": "#000000"}, {"offset": 1000, "color": "#FFFFFF"}
    ]});
    let pattern = json!({"type": "pattern", "pattern": "grid", "foreground": "#000000",
                         "background": "#FFFFFF", "scale": 2000});
    let drawn = [
        json!({"type": "polygon", "sides": 5, "fill": solid()}),
        json!({"type": "polygon", "sides": 6, "rounded": 200, "fill": solid()}),
        json!({"type": "star", "points": 5, "fill": solid(), "randomAmount": 300,
               "randomSeed": 7}),
        json!({"type": "path", "commands": [
            {"kind": "M", "values": [0, 0]}, {"kind": "L", "values": [1, 1]}
        ], "stroke": stroke(json!({}))}),
        json!({"type": "path", "commands": [
            {"kind": "M", "values": [0, 0]}, {"kind": "L", "values": [1, 0]},
            {"kind": "M", "values": [0, 1]}, {"kind": "L", "values": [1, 1]}
        ], "stroke": stroke(json!({})), "generator": {"kind": "box3d",
            "perspective": "one-point", "vanishing": [{"x": 500, "y": 50}], "depth": 1000,
            "faceFills": ["#FFFFFF"]}}),
        json!({"type": "rectangle", "cornerRadius": 500, "fill": solid()}),
        json!({"type": "rectangle", "fill": gradient}),
        json!({"type": "triangle", "fill": pattern}),
        json!({"type": "ellipse", "stroke": stroke(json!({"dash": "dotted"}))}),
        json!({"type": "line", "stroke": stroke(json!({"cap": "round"}))}),
        json!({"type": "line", "stroke": stroke(json!({"dash": "dashed"}))}),
    ];
    for shape in drawn {
        let mut shape = shape;
        shape["opacity"] = json!(400);
        let document = with_shape(shape.clone());
        let projected = project(&document).unwrap();
        assert!(
            matches!(&projected.elements[0], Element::Ellipse { .. }),
            "{shape}"
        );
        let Element::Svg { common, resource } = &projected.elements[1] else {
            panic!("{shape}: {:?}", projected.elements[1])
        };
        assert_eq!(common.opacity_permille, None, "{shape}");
        assert!(common.constraints.is_none(), "{shape}");
        let svg = svg_text(&projected, resource);
        // The editor fills a 3D box's faces without the opacity.
        assert_eq!(
            svg.contains("opacity=\"0.4\""),
            shape.get("generator").is_none(),
            "{shape}: {svg}"
        );
        assert_eq!(projected.resources.last().unwrap().id, *resource, "{shape}");
        projected.validate().unwrap();
        assert!(raster(&projected).get("error").is_none(), "{shape}");
    }

    // A stroke that is not a solid paint waits for E4.
    let document = with_shape(json!({"type": "triangle",
        "stroke": stroke(json!({"paint": gradient, "dash": "dashed"}))}));
    assert_eq!(project(&document).unwrap_err(), unsupported(1));

    // A fitted QR code that does not print, hidden, stays native, as the
    // editor writes it.
    let document = self::document(
        json!([{"id": "qr", "type": "qr-code", "transform": box_at(1000), "data": "x",
                "fitToBox": true, "visible": false, "quietZone": 2, "errorCorrection": "H"}]),
        |_| {},
    );
    let projected = project(&document).unwrap();
    assert!(matches!(
        &projected.elements[0],
        Element::QrCode { quiet_zone: 2, common, .. } if !common.visible
    ));
    assert!(projected.resources.is_empty());
}

/// A line is the segment across the middle of its box (story E3-52), written
/// as the editor writes it: a line v5 draws itself, along its box's
/// diagonal, in a box of no height about the same centre; a drawn line whose
/// box has no height in a box as tall as its stroke, about the same centre,
/// since v5 cuts the drawing to its box. Other boxes stay.
#[test]
fn a_line_is_written_across_the_middle_of_its_box() {
    let line = |transform: Value, extra: Value| {
        with_shape(json!({"type": "line", "transform": transform, "stroke": stroke(extra)}))
    };
    let placed = |document: &StudioDocument| {
        let projected = project(document).unwrap();
        projected.validate().unwrap();
        let element = projected.elements[1].clone();
        let transform = common(&element).transform.clone();
        let svg = match &element {
            Element::Svg { resource, .. } => Some(svg_text(&projected, resource)),
            _ => None,
        };
        (
            (transform.x, transform.y, transform.width, transform.height),
            transform.rotation_millidegrees,
            svg,
        )
    };
    let at = |y: i64, height: i64| {
        json!({"x": 10000, "y": y, "width": 8000, "height": height,
                                           "rotation": 30000})
    };

    // Native: 6000 high becomes 2 about the centre, 7001 high becomes 1.
    let (transform, rotation, svg) = placed(&line(at(1000, 6000), json!({})));
    assert_eq!(
        (transform, rotation, svg),
        ((10000, 3999, 8000, 2), 30000, None)
    );
    let (transform, ..) = placed(&line(at(1000, 7001), json!({})));
    assert_eq!(transform, (10000, 4500, 8000, 1));
    let (transform, ..) = placed(&line(at(4000, 2), json!({})));
    assert_eq!(transform, (10000, 4000, 8000, 2));

    // Drawn: a box of no height is as tall as the 300 µm stroke, or a
    // micrometre taller to keep its centre, and so is its drawing.
    let (transform, rotation, svg) = placed(&line(at(4000, 2), json!({"dash": "dashed"})));
    assert_eq!((transform, rotation), ((10000, 3851, 8000, 300), 30000));
    assert!(svg.unwrap().contains(r#"viewBox="0 0 8 0.3""#));
    let (transform, ..) = placed(&line(at(4000, 1), json!({"cap": "round"})));
    assert_eq!(transform, (10000, 3850, 8000, 301));
    // A drawn line whose box has a height keeps it, as the editor's drawing
    // of such a line has always printed.
    let (transform, _, svg) = placed(&line(at(1000, 6000), json!({"dash": "dotted"})));
    assert_eq!(transform, (10000, 1000, 8000, 6000));
    assert!(svg.unwrap().contains(r#"viewBox="0 0 8 6""#));
}

/// A drawn line whose box has no height and whose outline is no wider than
/// a 96 dpi pixel, 0.2646 mm, declares its drawing 8 times its size
/// (`drawingScale`), so that resvg draws the outline whole rather than as a
/// hairline, which a box as tall as the outline loses: it prints whole rows
/// where the renderer places its box. A wider outline's drawing keeps its
/// size.
#[test]
fn a_thin_drawn_line_prints_the_rows_of_its_box() {
    let line = |width: i64, extra: Value| {
        let mut stroke = stroke(extra);
        stroke["width"] = json!(width);
        with_shape(json!({"type": "line", "stroke": stroke,
                          "transform": {"x": 10000, "y": 4000, "width": 8000, "height": 2}}))
    };
    for (width, extra, declared, expected) in [
        (
            100,
            json!({"dash": "dashed"}),
            "64mm\" height=\"0.8mm",
            vec![(32, 47)],
        ),
        (
            100,
            json!({"cap": "round"}),
            "64mm\" height=\"0.8mm",
            vec![(32, 64)],
        ),
        (
            200,
            json!({"dash": "dotted"}),
            "64mm\" height=\"1.6mm",
            vec![(31, 20), (32, 18)],
        ),
        (
            250,
            json!({"cap": "square"}),
            "64mm\" height=\"2mm",
            vec![(31, 64), (32, 64)],
        ),
        (
            300,
            json!({"dash": "dashed"}),
            "8mm\" height=\"0.3mm",
            vec![(31, 48), (32, 47)],
        ),
    ] {
        let projected = project(&line(width, extra)).unwrap();
        let Element::Svg { resource, .. } = &projected.elements[1] else {
            panic!("a drawing");
        };
        let svg = svg_text(&projected, resource);
        assert!(
            svg.contains(&format!("width=\"{declared}\"")),
            "{width}: {svg}"
        );
        let raster = render::render(&projected, render::options_for_document(&projected)).unwrap();
        // The rows with a dot right of the ellipse, from 10 mm, and their dots.
        let width_px = raster.width as usize;
        let inked: Vec<(usize, usize)> = raster
            .pixels
            .chunks(width_px)
            .enumerate()
            .map(|(row, pixels)| {
                (
                    row,
                    pixels[80..].iter().filter(|&&pixel| pixel == 1).count(),
                )
            })
            .filter(|&(_, dots)| dots > 0)
            .collect();
        assert_eq!(inked, expected, "{width}");
    }
}

/// A drawn line whose box has a height keeps its drawing at its box's size,
/// however thin its outline: only a box `line_box` made as tall as the
/// outline is declared larger, so the drawing of a file written before
/// story E3-52 prints as it did.
#[test]
fn a_drawn_line_in_a_box_with_a_height_is_never_scaled() {
    for (height, extra) in [
        (3, json!({"dash": "dashed"})),
        (100, json!({"dash": "dashed"})),
        (1000, json!({"cap": "round"})),
        (6000, json!({"dash": "dotted"})),
    ] {
        let mut stroke = stroke(extra);
        stroke["width"] = json!(100);
        let projected = project(&with_shape(json!({"type": "line", "stroke": stroke,
            "transform": {"x": 10000, "y": 4000, "width": 8000, "height": height}})))
        .unwrap();
        let Element::Svg { common, resource } = &projected.elements[1] else {
            panic!("a drawing");
        };
        assert_eq!(common.transform.height, height, "{height}");
        let svg = svg_text(&projected, resource);
        let mm = f64::from(u32::try_from(height).unwrap()) / 1000.0;
        assert!(
            svg.contains(&format!("width=\"8mm\" height=\"{mm}mm\"")),
            "{height}: {svg}"
        );
    }
}

/// The text of a drawing is the editor's (`thermalSvgResource`), number
/// formatting included: a dashed rectangle with rounded corners and a
/// stroke 0.3 mm wide, half transparent, and an opaque gradient stop beside
/// one at half its alpha.
#[test]
fn a_drawing_is_written_as_the_editor_writes_it() {
    let document = with_shape(json!({"type": "rectangle", "cornerRadius": 1250,
        "opacity": 500,
        "fill": {"type": "linear", "angle": -45000, "stops": [
            {"offset": 0, "color": {"swatch": "ink"}}, {"offset": 333, "color": "#FFFFFF80"}
        ]},
        "stroke": stroke(json!({"dash": "dashed", "join": "round"}))}));
    let projected = project(&document).unwrap();
    let Element::Svg { resource, .. } = &projected.elements[1] else {
        panic!()
    };
    assert_eq!(
        svg_text(&projected, resource),
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 6\" width=\"8mm\" ",
            "height=\"6mm\"><defs><linearGradient id=\"gradient-drawn\" x1=\"0%\" y1=\"0%\" ",
            "x2=\"100%\" y2=\"0%\" gradientTransform=\"rotate(-45 .5 .5)\"><stop offset=\"0%\" ",
            "stop-color=\"#1a2b3c\" stop-opacity=\"1\"/><stop offset=\"33.3%\" ",
            "stop-color=\"#ffffff\" stop-opacity=\"0.5\"/></linearGradient></defs><rect ",
            "x=\"0.15\" y=\"0.15\" width=\"7.7\" height=\"5.7\" rx=\"1.25\" ",
            "fill=\"url(#gradient-drawn)\" stroke=\"#000000\" stroke-width=\"0.3\" ",
            "stroke-dasharray=\"3 2\" stroke-linecap=\"butt\" stroke-linejoin=\"round\" ",
            "opacity=\"0.5\"/></svg>"
        )
    );
}

/// The black dots of a projected page, as column and row.
fn dots(document: &Document) -> BTreeSet<(i64, i64)> {
    let raster = render::render(document, render::options_for_document(document)).unwrap();
    let mut dots = BTreeSet::new();
    for y in 0..raster.height {
        for x in 0..raster.width {
            if raster.pixels[(y * raster.width + x) as usize] == 1 {
                dots.insert((i64::from(x), i64::from(y)));
            }
        }
    }
    dots
}

/// A native ellipse's outline (v5 `ellipse`) prints where the drawing of
/// the same ellipse does, which strokes it inset by half the outline's
/// width (`thermalSvgResource`), as mb-studio's canvas shows it
/// (`insetOutline`): both are the band the outline's width about that
/// ellipse. A fill of white to white sends the ellipse through the drawing
/// without adding a dot. resvg draws the drawing at 96 pixels per inch,
/// about two dots at 203 dpi, before it is scaled to the box, so the two
/// agree within a few dots rather than dot for dot, and an outline under
/// 0.4 mm, under 1.5 of those pixels, prints up to a third thinner or
/// thicker drawn.
#[test]
fn a_native_ellipse_outline_prints_where_its_drawing_does() {
    let white = json!({"type": "linear", "stops": [
        {"offset": 0, "color": "#FFFFFF"}, {"offset": 1000, "color": "#FFFFFF"}
    ]});
    let cases = [
        (15_000, 9_000, 600),
        (15_000, 9_000, 200),
        (10_000, 10_000, 300),
        (30_000, 16_000, 1_000),
        (5_000, 15_000, 400),
        (5_000, 15_000, 1_000),
        (7_500, 1_250, 200),
        (6_000, 4_000, 2_000),
    ];
    let bounds = |dots: &BTreeSet<(i64, i64)>| {
        let xs = dots.iter().map(|dot| dot.0);
        let ys = dots.iter().map(|dot| dot.1);
        [xs.clone().min(), ys.clone().min(), xs.max(), ys.max()].map(Option::unwrap)
    };
    // How far each dot of `from` lies from the nearest dot of `to`, in dots
    // across or down, whichever is more.
    let apart = |from: &BTreeSet<(i64, i64)>, to: &BTreeSet<(i64, i64)>| -> Vec<i64> {
        from.iter()
            .map(|&(x, y)| {
                to.iter()
                    .map(|&(u, v)| (x - u).abs().max((y - v).abs()))
                    .min()
                    .unwrap()
            })
            .collect()
    };
    let beside =
        |apart: &[i64]| apart.iter().filter(|&&far| far <= 1).count() as f64 / apart.len() as f64;
    for (width, height, outline) in cases {
        let native = json!({"id": "e", "type": "ellipse",
            "transform": {"x": 2000, "y": 2000, "width": width, "height": height},
            "stroke": {"paint": solid(), "width": outline}});
        let mut drawn = native.clone();
        drawn["fill"] = white.clone();
        let native = project(&document(json!([native]), |_| {})).unwrap();
        let drawn = project(&document(json!([drawn]), |_| {})).unwrap();
        assert!(matches!(native.elements[0], Element::Ellipse { .. }));
        assert!(matches!(drawn.elements[0], Element::Svg { .. }));
        let (native, drawn) = (dots(&native), dots(&drawn));
        let case = format!(
            "{width} by {height} µm, outline {outline} µm: {} dots native, {} drawn",
            native.len(),
            drawn.len()
        );
        let ratio = drawn.len() as f64 / native.len() as f64;
        let thick = outline >= 400;
        let counts = if thick { 0.9..=1.1 } else { 0.65..=1.3 };
        assert!(counts.contains(&ratio), "{case}");
        for (native, drawn) in bounds(&native).into_iter().zip(bounds(&drawn)) {
            assert!((native - drawn).abs() <= 1, "{case}");
        }
        let (native_apart, drawn_apart) = (apart(&native, &drawn), apart(&drawn, &native));
        assert!(native_apart.iter().all(|&far| far <= 3), "{case}");
        assert!(drawn_apart.iter().all(|&far| far <= 3), "{case}");
        if thick {
            // A dot of either beside a dot of the other, nearly all of them.
            assert!(beside(&native_apart) >= 0.99, "{case}");
            assert!(beside(&drawn_apart) >= 0.95, "{case}");
        }
    }
}

/// Two elements with the same drawing share its one resource.
#[test]
fn the_same_drawing_is_one_resource() {
    let star = |id: &str, x: i64| json!({"id": id, "type": "star", "points": 6, "transform": box_at(x), "fill": solid()});
    let document = document(json!([star("a", 1000), star("b", 20000)]), |_| {});
    let projected = project(&document).unwrap();
    let resources: Vec<&str> = projected
        .elements
        .iter()
        .map(|element| match element {
            Element::Svg { resource, .. } => resource.as_str(),
            _ => panic!(),
        })
        .collect();
    assert_eq!(resources[0], resources[1]);
    assert_eq!(projected.resources.len(), 1);
}

/// A page with no drawn element, a fitted QR code in the agent's form
/// among them, writes no SVG resource of its own: only the resources of
/// the document it uses.
#[test]
fn a_page_without_drawings_writes_no_svg_resource() {
    let document = document(
        json!([
            {"id": "r", "type": "rectangle", "transform": box_at(1000), "fill": solid(),
             "stroke": stroke(json!({"dash": "solid"}))},
            {"id": "l", "type": "line", "transform": box_at(10000), "stroke": stroke(json!({}))},
            {"id": "img", "type": "image", "transform": box_at(20000), "resource": logo_hash()},
            {"id": "qr", "type": "qr-code", "transform": box_at(30000), "data": "x",
             "errorCorrection": "M", "fitToBox": true}
        ]),
        |_| {},
    );
    let agent = first_page(&document, &ProjectOptions::default()).unwrap();
    assert_eq!(agent.resources.len(), 1);
    assert_eq!(agent.resources[0].sha256, logo_hash());
    assert!(matches!(&agent.elements[3], Element::QrCode { .. }));
    // The print form draws the QR code, its one drawing.
    let printed = project(&document).unwrap();
    assert_eq!(printed.resources.len(), 2);
    assert_eq!(printed.resources[1].media_type, "image/svg+xml");
}

/// A fitted QR code at 203 dpi: `x` at level M is 21 modules, 29 dots with
/// the default quiet zone of 4. A box 3.6 mm square has 29 dots, one of
/// 3.5 mm only 28, which is `render.qr_too_small` with the 29 dots it needs.
/// Its ink is black, or white for a light colour; data no QR code holds is
/// `render.qr`.
#[test]
fn a_fitted_qr_code_needs_a_dot_per_module() {
    let qr = |side: i64, data: &str, colour: Option<&str>| {
        let mut element = json!({"id": "qr", "type": "qr-code", "data": data,
            "errorCorrection": "M", "fitToBox": true,
            "transform": {"x": 1000, "y": 1000, "width": side + 2000, "height": side}});
        if let Some(colour) = colour {
            element["color"] = json!(colour);
        }
        project(&document(json!([element]), |_| {}))
    };
    let projected = qr(3600, "x", None).unwrap();
    let Element::Svg { resource, common } = &projected.elements[0] else {
        panic!()
    };
    assert!(common.constraints.as_ref().unwrap().preserve_aspect);
    let svg = svg_text(&projected, resource);
    assert!(
        svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"29\" height=\"29\"><path d=\"M4 4h7v1h-7z"),
        "{svg}"
    );
    assert!(svg.ends_with("\" fill=\"#000000\"/></svg>"), "{svg}");
    let light = qr(3600, "x", Some("#C0C0C0")).unwrap();
    let Element::Svg { resource, .. } = &light.elements[0] else {
        panic!()
    };
    assert!(svg_text(&light, resource).ends_with("\" fill=\"#ffffff\"/></svg>"));

    let error = qr(3500, "x", None).unwrap_err();
    assert_eq!(
        error,
        ProjectError {
            code: ProjectErrorCode::QrTooSmall,
            page: Some(0),
            element: Some(0),
            dots: Some(29),
        }
    );
    assert_eq!(
        error.message(),
        "This QR code needs at least {dots} printer dots. Enlarge it or shorten its data."
    );
    assert_eq!(
        error.to_string(),
        "render.qr_too_small: This QR code needs at least 29 printer dots. Enlarge it or \
         shorten its data. (page 0, element 0)"
    );
    assert_eq!(qr(3600, "", None).unwrap_err().code, ProjectErrorCode::Qr);
    assert_eq!(
        qr(30000, &"\u{e9}".repeat(1500), None).unwrap_err().code,
        ProjectErrorCode::Qr
    );
}

/// A fitted QR code whose quiet zone v5 cannot hold, which only a document
/// the validation has not read can carry, is refused with
/// `project.out_of_range`, as a native code's is, and the largest quiet
/// zone v5 holds in the largest box draws without overflow.
#[test]
fn a_fitted_qr_code_s_quiet_zone_is_what_v5_holds() {
    let qr = |quiet_zone: i64, side: u64| {
        let element = json!({"id": "qr", "type": "qr-code", "data": "x",
            "errorCorrection": "M", "fitToBox": true, "quietZone": 4,
            "transform": {"x": 1000, "y": 1000, "width": 3600, "height": 3600}});
        let mut value = serde_json::to_value(document(json!([element]), |_| {})).unwrap();
        let element = &mut value["pages"][0]["elements"][0];
        element["quietZone"] = json!(quiet_zone);
        element["transform"]["width"] = json!(side);
        element["transform"]["height"] = json!(side);
        let unchecked: StudioDocument = serde_json::from_value(value).unwrap();
        project(&unchecked)
    };
    for quiet_zone in [i64::MAX, i64::MIN, 256, -1] {
        assert_eq!(
            qr(quiet_zone, 3600).unwrap_err(),
            ProjectError {
                code: ProjectErrorCode::OutOfRange,
                page: Some(0),
                element: Some(0),
                dots: None,
            },
            "{quiet_zone}"
        );
    }
    // 21 modules and 2 × 255 of quiet zone need 531 dots.
    assert_eq!(qr(255, 3600).unwrap_err().dots, Some(531));
    let side = u64::try_from(i64::MAX).unwrap();
    match qr(255, side) {
        Ok(projected) => assert!(matches!(&projected.elements[0], Element::Svg { .. })),
        Err(error) => assert_eq!(error.code, ProjectErrorCode::OutOfRange),
    }
}

/// A line or an unfilled shape that draws nothing in v6, which v5 would
/// refuse, is written hidden with a stroke of 1 µm.
#[test]
fn what_draws_nothing_is_written_hidden() {
    let document = document(
        json!([
            {"id": "line", "type": "line", "transform": box_at(1000),
             "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 0}},
            {"id": "empty", "type": "ellipse", "transform": box_at(10000)},
            {"id": "thin", "type": "triangle", "transform": box_at(20000),
             "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 0}},
            {"id": "filled", "type": "triangle", "transform": box_at(30000),
             "fill": {"type": "solid", "color": "#000000"},
             "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 0}}
        ]),
        |_| {},
    );
    let projected = project(&document).unwrap();
    let widths: Vec<(bool, i64)> = projected
        .elements
        .iter()
        .map(|element| match element {
            Element::Line {
                common,
                stroke_width,
                ..
            }
            | Element::Ellipse {
                common,
                stroke_width,
                ..
            }
            | Element::Triangle {
                common,
                stroke_width,
                ..
            } => (common.visible, *stroke_width),
            _ => panic!(),
        })
        .collect();
    assert_eq!(widths, [(false, 1), (false, 1), (false, 1), (true, 0)]);
    projected.validate().unwrap();
    // They print nothing: the page prints as the filled triangle alone.
    let mut alone = projected.clone();
    alone.elements.drain(..3);
    assert_eq!(raster(&projected), raster(&alone));
}

fn image(extra: Value) -> Value {
    let mut image = json!({"id": "img", "type": "image", "transform": box_at(1000),
                           "resource": logo_hash()});
    image
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    image
}

fn crop_of(document: &Document) -> Option<[i64; 4]> {
    document.elements.iter().find_map(|element| match element {
        Element::Image {
            crop:
                Some(Bounds {
                    x,
                    y,
                    width,
                    height,
                }),
            ..
        } => Some([*x, *y, *width, *height]),
        _ => None,
    })
}

/// v6 reads a crop in permille of the source (E1 question 4); v5 in pixels
/// of the 8 by 8 logo, read from its header.
#[test]
fn a_crop_is_written_in_source_pixels() {
    let document = document(
        json!([image(
            json!({"crop": {"x": 125, "y": 250, "width": 750, "height": 500},
                            "fit": "cover"})
        )]),
        |_| {},
    );
    let projected = project(&document).unwrap();
    assert_eq!(crop_of(&projected), Some([1, 2, 6, 4]));
    let Element::Image { resource, .. } = &projected.elements[0] else {
        panic!()
    };
    assert_eq!(*resource, logo_hash());
    // `cover` does not keep the aspect; `contain`, the default, does.
    assert!(common(&projected.elements[0]).constraints.is_none());
    projected.validate().unwrap();

    // From the store, when the document leaves the bytes out.
    let (package, store) = in_store(&document);
    let error = project(&package).unwrap_err();
    assert_eq!(
        (error.code, error.element),
        (ProjectErrorCode::ResourceMissing, Some(0))
    );
    let options = ProjectOptions {
        store: Some(&store),
        ..THERMAL
    };
    // An empty `dataBase64` leaves the bytes out too, as the page sends a
    // resource the store holds.
    let mut empty = package.clone();
    empty.resources[0].data_base64 = Some(String::new());
    let error = project(&empty).unwrap_err();
    assert_eq!(
        (error.code, error.element),
        (ProjectErrorCode::ResourceMissing, Some(0))
    );
    assert_eq!(
        crop_of(&first_page(&empty, &options).unwrap()),
        Some([1, 2, 6, 4])
    );
    let mut stored = first_page(&package, &options).unwrap();
    assert_eq!(crop_of(&stored), Some([1, 2, 6, 4]));
    assert!(stored.resources[0].data_base64.is_empty());
    assert!(stored.resources[0].reads_store());
    stored.resolve_resources(&store).unwrap();
    assert_eq!(raster(&stored), raster(&projected));

    // Bytes whose header gives no size.
    let mut broken = package.clone();
    broken.resources[0].data_base64 = Some("AAAA".into());
    let error = project(&broken).unwrap_err();
    assert_eq!(
        (error.code, error.element),
        (ProjectErrorCode::ImageSize, Some(0))
    );

    // An uncropped image reads no bytes.
    let document = self::document(json!([image(json!({}))]), |_| {});
    let (package, _) = in_store(&document);
    let projected = project(&package).unwrap();
    assert_eq!(crop_of(&projected), None);
    let constraints = common(&projected.elements[0]).constraints.as_ref();
    assert!(constraints.is_some_and(|constraints| constraints.preserve_aspect));
}

/// v5 dithers a page with one setting: the image hint the editor prefers is
/// merged into the profile's raster, and an inverted image is listed.
#[test]
fn image_hints_are_merged_as_the_editor_merges_them() {
    let hinted = |hints: &[Value]| {
        let elements: Vec<Value> = hints
            .iter()
            .enumerate()
            .map(|(index, hint)| {
                let mut element = image(json!({"rasterHint": hint}));
                element["id"] = json!(format!("img{index}"));
                element
            })
            .collect();
        let document = document(Value::Array(elements), |value| {
            value["outputs"][0]["raster"] = json!({"dither": "threshold", "threshold": 100});
        });
        project(&document).unwrap()
    };
    let dither = |document: &Document| document.extensions["makersbrain.render:dither"].clone();
    assert_eq!(
        dither(&hinted(&[])),
        json!({"algorithm": "threshold", "threshold": 100})
    );
    assert_eq!(
        dither(&hinted(&[json!({"threshold": 50})])),
        json!({"algorithm": "threshold", "threshold": 50})
    );
    assert_eq!(
        dither(&hinted(&[
            json!({"dither": "bayer"}),
            json!({"dither": "atkinson", "threshold": 70}),
            json!({"dither": "floyd-steinberg"}),
        ])),
        json!({"algorithm": "floyd-steinberg", "threshold": 100})
    );
    assert_eq!(
        dither(&hinted(&[
            json!({"dither": "bayer"}),
            json!({"dither": "atkinson", "threshold": 70}),
        ])),
        json!({"algorithm": "atkinson", "threshold": 70})
    );
    let inverted = hinted(&[json!({"invert": true}), json!({"invert": false})]);
    assert_eq!(
        inverted.extensions["makersbrain.render:images"],
        json!({"img0": {"invert": true}})
    );
    assert_eq!(
        dither(&inverted),
        json!({"algorithm": "threshold", "threshold": 100})
    );
    assert!(
        !hinted(&[])
            .extensions
            .contains_key("makersbrain.render:images")
    );
    // Both images name the logo: it is written once.
    assert_eq!(inverted.resources.len(), 1);
    inverted.validate().unwrap();
}

#[test]
fn data_fields_and_other_extensions_are_kept() {
    let document = document(json!([]), |value| {
        value["data"] = json!({
            "fields": [{"key": "name", "label": "Name"}, {"key": "price"}],
            "derived": [{"name": "total", "expression": "{{price}}"}]
        });
        value["extensions"] = json!({"example.app:note": {"kept": true}});
    });
    let projected = project(&document).unwrap();
    let fields: Vec<(&str, &str)> = projected
        .fields
        .iter()
        .map(|field| (field.key.as_str(), field.label.as_str()))
        .collect();
    assert_eq!(
        fields,
        [("name", "Name"), ("price", "price"), ("total", "total")]
    );
    assert_eq!(
        projected.extensions["example.app:note"],
        json!({"kept": true})
    );
    projected.validate().unwrap();
}

/// A document `validate` would refuse, changed after it was validated, is
/// refused with an error and never panics the projection.
#[test]
fn a_reference_that_names_nothing_is_an_error() {
    let valid = document(
        json!([
            {"id": "r", "type": "rectangle", "transform": box_at(1000),
             "fill": {"type": "solid", "color": {"swatch": "ink"}}},
            {"id": "t", "type": "text", "transform": box_at(10000), "story": "s1",
             "overflow": "word-wrap"},
            {"id": "img", "type": "image", "transform": box_at(20000), "resource": logo_hash()},
            {"id": "a", "type": "group", "transform": box_at(0), "children": ["b"]},
            {"id": "b", "type": "group", "transform": box_at(0), "children": ["r"]}
        ]),
        |_| {},
    );
    let reference = |element| ProjectError {
        code: ProjectErrorCode::Reference,
        page: Some(0),
        element: Some(element),
        dots: None,
    };
    let mut document = valid.clone();
    document.swatches.clear();
    assert_eq!(project(&document).unwrap_err(), reference(0));
    let mut document = valid.clone();
    document.stories.clear();
    assert_eq!(project(&document).unwrap_err(), reference(1));
    let mut document = valid.clone();
    document.fonts.clear();
    assert_eq!(project(&document).unwrap_err(), reference(1));
    let mut document = valid.clone();
    document.resources.remove(0);
    assert_eq!(project(&document).unwrap_err(), reference(2));
    // Groups that hold each other end the walk up the groups.
    let mut value = serde_json::to_value(&valid).unwrap();
    value["pages"][0]["elements"][4]["children"] = json!(["a"]);
    let document: StudioDocument = serde_json::from_value(value).unwrap();
    let projected = project(&document).unwrap();
    assert_eq!(
        common(&projected.elements[3]).group_id.as_deref(),
        Some("b")
    );
    assert_eq!(
        common(&projected.elements[4]).group_id.as_deref(),
        Some("a")
    );
}

#[test]
fn every_code_has_a_fixed_message() {
    let codes = [
        (ProjectErrorCode::UnknownPage, "project.unknown_page"),
        (ProjectErrorCode::UnknownProfile, "project.unknown_profile"),
        (ProjectErrorCode::NoDpi, "project.no_dpi"),
        (ProjectErrorCode::Unsupported, "project.unsupported"),
        (ProjectErrorCode::Reference, "project.reference"),
        (
            ProjectErrorCode::ResourceMissing,
            "project.resource_missing",
        ),
        (ProjectErrorCode::ImageSize, "project.image_size"),
        (ProjectErrorCode::OutOfRange, "project.out_of_range"),
        (ProjectErrorCode::QrTooSmall, "render.qr_too_small"),
        (ProjectErrorCode::Qr, "render.qr"),
    ];
    for (code, text) in codes {
        assert_eq!(code.as_str(), text);
        assert_eq!(code.to_string(), text);
        assert!(code.message().ends_with('.'));
    }
}
