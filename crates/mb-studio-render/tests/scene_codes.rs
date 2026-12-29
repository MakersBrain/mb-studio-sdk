// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-08: barcodes and QR codes in the scene. In a scene with a dpi
//! each code prints, drawn to dots as `scene_support::codes` draws it for
//! story E4-17, the dots v5 prints today (but for an unfitted QR code whose
//! npm matrix is not the `qrcode` crate's, which `tests/scene_corpus.rs`
//! lists): `atelier-products` its record's bytes. Every QR code takes the
//! npm package's matrix, in a scene without a dpi a code fills its box, and
//! each code's group carries its kind and data. `tests/scene_corpus.rs` does
//! the same for the converted goldens of the corpus.
#![cfg(all(feature = "model", feature = "v5"))]

mod scene_support;

use std::path::{Path, PathBuf};

use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{
    BitmapText, Code, ErrorCorrection, Geometry, Group, Item, PageScene, Paint, SceneError,
    SceneErrorCode, SceneOptions, Shape, Symbology, build_page_by_id, build_page_partial_by_id,
};
use serde_json::{Value, json};

use scene_support::codes::{matrix_hash, qr_codes};

fn fixtures(folder: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(folder)
}

fn read_json(path: &Path) -> Value {
    let bytes = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn validated(value: Value) -> StudioDocument {
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// A one-page document, 60 by 40 mm, of `elements`, through output `o`.
fn page_of(elements: Value, output: Value) -> Value {
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "codes",
        "title": "Codes",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [{"id": "p", "size": {"width": 60000, "height": 40000}, "elements": elements}],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [output]
    })
}

/// A thermal output at `dpi`, or a PDF without one.
fn output(dpi: Option<u64>) -> Value {
    match dpi {
        Some(dpi) => json!({
            "id": "o", "name": "O", "kind": "image", "colour": {"space": "mono"}, "dpi": dpi
        }),
        None => json!({"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}),
    }
}

fn transform(x: i64, y: i64, width: u64, height: u64) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

/// The one code group of each element group of a scene, in paint order.
fn code_groups(scene: &PageScene) -> Vec<&Group> {
    scene
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Group(element) => match element.items.as_slice() {
                [Item::Group(code)] if code.code.is_some() => Some(code),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The module grid of a code's group.
fn grid(code: &Group) -> (&Vec<f64>, &Vec<f64>, &Vec<String>) {
    let grids: Vec<_> = code
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Shape(Shape {
                geometry:
                    Geometry::Modules {
                        columns,
                        rows,
                        dark,
                    },
                ..
            }) => Some((columns, rows, dark)),
            _ => None,
        })
        .collect();
    let [grid] = grids.as_slice() else {
        panic!("not one module grid: {code:?}");
    };
    *grid
}

/// The QR codes of the valid documents have the npm package's matrix for
/// their data (`fixtures/qr/npm-qrcode.json`).
#[test]
fn the_valid_documents_qr_codes_have_the_npm_matrix() {
    let npm = read_json(&fixtures("qr").join("npm-qrcode.json"));
    let document = validated(read_json(&fixtures("v6/valid").join("label-thermal.json")));
    let (scene, _) =
        build_page_partial_by_id(&document, "p1", "o-m110", &SceneOptions::default()).unwrap();
    let codes = qr_codes(&scene);
    assert_eq!(codes.len(), 1);
    for (data, level, rows) in codes {
        let case = npm["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["data"] == data.as_str() && case["errorCorrection"] == level)
            .unwrap_or_else(|| panic!("{data} {level} is not in the fixture"));
        assert_eq!(rows.len(), case["size"].as_u64().unwrap() as usize);
        assert_eq!(
            matrix_hash(&rows),
            case["modules"].as_str().unwrap(),
            "{data}"
        );
    }
}

/// Each code's group carries its kind and its data, and what the SVG
/// backend's `data-mb` markers write: a QR code's error correction, quiet
/// zone and fit, and a barcode's symbology and human-readable line (story
/// E4-29).
#[test]
fn a_code_s_group_carries_its_kind_and_data() {
    let document = validated(read_json(&fixtures("v6/valid").join("label-thermal.json")));
    let (scene, _) =
        build_page_partial_by_id(&document, "p1", "o-m110", &SceneOptions::default()).unwrap();
    let codes: Vec<&Code> = code_groups(&scene)
        .iter()
        .map(|group| group.code.as_ref().unwrap())
        .collect();
    assert_eq!(
        codes,
        [
            &Code::Qr {
                data: "https://example.com/p/MUG-001".into(),
                error_correction: ErrorCorrection::M,
                quiet_zone: 4,
                fit_to_box: false,
            },
            &Code::Barcode {
                symbology: Symbology::Code128,
                data: "MUG-001".into(),
                human_readable: true,
            },
        ]
    );
    let value: Value = serde_json::from_str(&scene.to_json()).unwrap();
    assert_eq!(
        value["items"][4]["items"][0]["code"],
        json!({"kind": "barcode", "symbology": "code128", "data": "MUG-001", "humanReadable": true})
    );
    let quiet = json!({
        "kind": "qr", "data": "a", "errorCorrection": "H", "quietZone": 0, "fitToBox": true
    });
    let read: Code = serde_json::from_value(quiet.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), quiet);
    // The element's group holds the code's group, which has no element of
    // its own, no transform and no clip.
    for group in code_groups(&scene) {
        assert!(group.element.is_none() && group.transform.is_none() && group.clip.is_none());
    }
}

/// In a scene without a dpi a code is drawn at its box size: a barcode's
/// modules share its box's width, and its human-readable line takes a
/// quarter of its height, at most 4 mm, in the bitmap face on a dot a tenth
/// of that band; a QR code's modules fill its box's shorter side with the
/// quiet zone, centred, fitted or not.
#[test]
fn a_code_without_a_dpi_fills_its_box() {
    // The price tags' barcode, on the A4 sheet, which has no dpi.
    let document = validated(read_json(
        &fixtures("v6/valid").join("price-tags-batch.json"),
    ));
    let (scene, _) =
        build_page_partial_by_id(&document, "tag", "o-a4", &SceneOptions::default()).unwrap();
    assert_eq!(scene.dpi, None);
    let [code] = code_groups(&scene)[..] else {
        panic!("{scene:?}");
    };
    let (columns, rows, dark) = grid(code);
    assert_eq!(dark.len(), 1);
    assert_eq!(columns.len(), dark[0].len() + 1);
    assert_eq!((columns[0], *columns.last().unwrap()), (4000.0, 36000.0));
    assert_eq!(rows, &[16500.0, 23500.0]);
    assert_eq!(code.items.len(), 1);

    let elements = json!([
        {"id": "b", "type": "barcode", "transform": transform(1000, 2000, 40000, 10000),
         "data": "MB-0042", "symbology": "code128"},
        {"id": "q", "type": "qr-code", "transform": transform(45000, 2000, 12000, 20000),
         "data": "{{qr}}", "errorCorrection": "M", "fitToBox": true}
    ]);
    let document = validated(page_of(elements, output(None)));
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    let [barcode, qr] = code_groups(&scene)[..] else {
        panic!("{scene:?}");
    };
    // The band is 2.5 mm, a quarter of 10 mm, so its dot is 250 µm.
    let (columns, rows, _) = grid(barcode);
    assert_eq!((columns[0], *columns.last().unwrap()), (1000.0, 41000.0));
    assert_eq!(rows, &[2000.0, 9500.0]);
    let [_, Item::BitmapText(line)] = barcode.items.as_slice() else {
        panic!("{barcode:?}");
    };
    assert_eq!((line.dot, line.scale, line.cells.len()), (250.0, 1, 7));
    // The band is dots 38 to 48 from the top, and the 8-dot glyphs stand on
    // its bottom; the 7 cells of 8 dots are centred in the 160 dots from 4
    // to 164: from 56 to 112.
    assert!(line.cells.iter().all(|cell| cell.y == 40));
    let lefts: Vec<i64> = line.cells.iter().map(|cell| cell.x).collect();
    assert_eq!(lefts, [56, 64, 72, 80, 88, 96, 104]);
    // 21 modules and 4 on each side in the 12 mm side, centred down the
    // 20 mm height: 29 modules of 12000 / 29 µm from y 6000.
    let (columns, rows, dark) = grid(qr);
    assert_eq!(dark.len(), 21);
    assert_eq!(columns.len(), 22);
    let module = 12_000.0 / 29.0;
    for (index, (column, row)) in columns.iter().zip(rows).enumerate() {
        let index = index as f64;
        assert!((column - (45_000.0 + module * (4.0 + index))).abs() < 0.001);
        assert!((row - (6_000.0 + module * (4.0 + index))).abs() < 0.001);
    }
    // No white square under a code for a vector output.
    assert_eq!(qr.items.len(), 1);
}

/// What the scene cannot draw of a code is an error of its own, with the
/// engine's sentence: data its barcode type cannot encode (among them a
/// Code 39's that hold `*`, its start and stop character), QR data that is
/// empty or too long, and a fitted QR code with fewer dots than its modules
/// and quiet zone, which gives the dots it needs.
#[test]
fn what_a_code_cannot_draw_is_an_error_of_its_own() {
    let refused = |element: Value, dpi: Option<u64>| {
        // Unvalidated, so that the schema's bounds do not refuse it first.
        let document: StudioDocument =
            serde_json::from_value(page_of(json!([element]), output(dpi))).unwrap();
        build_page_partial_by_id(&document, "p", "o", &SceneOptions::default()).unwrap_err()
    };
    let at = |code: SceneErrorCode, dots: Option<u32>| SceneError {
        code,
        page: Some(0),
        element: Some(0),
        dots,
    };
    let barcode = json!({"id": "b", "type": "barcode", "transform": transform(0, 0, 30000, 10000),
                         "data": "590123412345", "symbology": "ean13"});
    let mut star = barcode.clone();
    star["data"] = json!("MB*42");
    star["symbology"] = json!("code39");
    for dpi in [Some(203), None] {
        assert_eq!(
            refused(barcode.clone(), dpi),
            at(SceneErrorCode::Barcode, None)
        );
        assert_eq!(
            refused(star.clone(), dpi),
            at(SceneErrorCode::Barcode, None)
        );
    }
    let qr = |data: &str, fit: bool, side: u64, quiet_zone: i64| {
        json!({"id": "q", "type": "qr-code", "transform": transform(0, 0, side, side),
               "data": data, "errorCorrection": "M", "fitToBox": fit, "quietZone": quiet_zone})
    };
    assert_eq!(
        refused(qr("", false, 20000, 4), None),
        at(SceneErrorCode::Qr, None)
    );
    let long = "x".repeat(2400);
    assert_eq!(
        refused(qr(&long, true, 20000, 4), Some(203)),
        at(SceneErrorCode::Qr, None)
    );
    // 3.5 mm is 28 dots at 203 dpi: one too few for 21 modules and 4 on
    // each side.
    let error = refused(qr("common", true, 3500, 4), Some(203));
    assert_eq!(error, at(SceneErrorCode::QrTooSmall, Some(29)));
    assert_eq!(
        error.to_string(),
        "scene.qr_too_small: This QR code needs at least 29 printer dots. Enlarge it or shorten \
         its data. (page 0, element 0)"
    );
    assert!(!error.code.is_pending());
    // One more dot is enough, an unfitted code of that size draws with one
    // dot a module, past its box, and without a dpi the fitted code fills
    // its box.
    let draws = |element: Value, dpi: Option<u64>| {
        let document = validated(page_of(json!([element]), output(dpi)));
        build_page_by_id(&document, "p", "o", &SceneOptions::default()).is_ok()
    };
    assert!(draws(qr("common", true, 3600, 4), Some(203)));
    assert!(draws(qr("common", false, 3500, 4), Some(203)));
    assert!(draws(qr("common", true, 3500, 4), None));
    // A code past a thousand kilometres, which only an unvalidated document
    // holds, is out of range, at a dpi or not.
    for dpi in [Some(203), None] {
        for x in [1_000_000_000_000_001_i64, -9_000_000_000_000_000_000] {
            let mut far = barcode.clone();
            far["data"] = json!("5901234123457");
            far["transform"]["x"] = json!(x);
            assert_eq!(refused(far, dpi), at(SceneErrorCode::OutOfRange, None));
            let mut far = qr("common", dpi.is_some(), 20000, 4);
            far["transform"]["y"] = json!(x);
            assert_eq!(refused(far, dpi), at(SceneErrorCode::OutOfRange, None));
        }
    }
    // A quiet zone past the schema's 16 modules is out of range.
    assert_eq!(
        refused(qr("common", false, 20000, 17), Some(203)),
        at(SceneErrorCode::OutOfRange, None)
    );
    assert_eq!(SceneErrorCode::Barcode.as_str(), "scene.barcode");
    assert_eq!(SceneErrorCode::Qr.as_str(), "scene.qr");
    assert_eq!(
        SceneErrorCode::Barcode.message(),
        "A barcode's data cannot be encoded in its barcode type."
    );
    assert_eq!(
        SceneErrorCode::Qr.message(),
        "A QR code's data is not valid or is too long."
    );
}

/// A fitted QR code in a scene with a dpi has the white square v5 pastes
/// under its modules (the editor's drawing, decoded on white) when it is
/// upright; turned, v5 merges the drawing darken-only, so the scene leaves
/// the square out, and the modules too when they print white.
#[test]
fn a_fitted_code_s_white_square_shows_only_upright() {
    let fitted = |rotation: i64, colour: &str| {
        let elements = json!([{
            "id": "q", "type": "qr-code",
            "transform": {"x": 2000, "y": 2000, "width": 15000, "height": 12000,
                          "rotation": rotation},
            "data": "common", "errorCorrection": "M", "fitToBox": true, "color": colour
        }]);
        let document = validated(page_of(elements, output(Some(203))));
        let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
        code_groups(&scene)[0]
            .items
            .iter()
            .map(|item| match item {
                Item::Shape(Shape {
                    geometry,
                    fill: Some(Paint::Solid { colour }),
                    ..
                }) => match geometry {
                    Geometry::Path { .. } => format!("square {}", colour.hex()),
                    Geometry::Modules { .. } => format!("modules {}", colour.hex()),
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(fitted(0, "#333333"), ["square #ffffff", "modules #333333"]);
    assert_eq!(fitted(0, "#EEEEEE"), ["square #ffffff", "modules #eeeeee"]);
    assert_eq!(fitted(90_000, "#333333"), ["modules #333333"]);
    assert!(fitted(90_000, "#EEEEEE").is_empty());
}

/// Two builds of a page with codes give the same scene, which reads back
/// from its JSON form.
#[test]
fn a_scene_with_codes_reads_back_and_builds_the_same_twice() {
    for (name, page, profile) in [
        ("label-thermal.json", "p1", "o-m110"),
        ("price-tags-batch.json", "tag", "o-a4"),
    ] {
        let document = validated(read_json(&fixtures("v6/valid").join(name)));
        let build = || {
            build_page_partial_by_id(&document, page, profile, &SceneOptions::default())
                .unwrap()
                .0
        };
        let scene = build();
        assert_eq!(scene.to_json(), build().to_json());
        assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
    }
}

/// The lines under the bars are cells of the bitmap face whose dot is the
/// scene's dot.
#[test]
fn a_human_readable_line_is_bitmap_cells_on_the_scene_s_dots() {
    let document = validated(read_json(&fixtures("v6/valid").join("label-thermal.json")));
    let (scene, _) =
        build_page_partial_by_id(&document, "p1", "o-m110", &SceneOptions::default()).unwrap();
    let barcode = code_groups(&scene)[1];
    let [
        Item::Shape(_),
        Item::BitmapText(BitmapText {
            dot, scale, cells, ..
        }),
    ] = barcode.items.as_slice()
    else {
        panic!("{barcode:?}");
    };
    assert_eq!((*dot, *scale), (125.123, 1));
    // `MUG-001`: seven cells side by side, on one row.
    assert_eq!(cells.len(), 7);
    assert!(
        cells
            .windows(2)
            .all(|pair| pair[1].x == pair[0].x + 8 && pair[1].y == pair[0].y)
    );
}

#[cfg(feature = "v5")]
mod against_v5 {
    //! The codes of a scene, drawn to dots, against the dots v5 prints.

    use super::*;
    use mb_studio_render::project::{ProjectOptions, project_page};
    use mb_studio_render::v5::raster::GrayRaster;
    use sha2::{Digest, Sha256};

    use crate::scene_support::codes::against_v5::{differences, v5_page};
    use crate::scene_support::codes::{Dots, draw_codes};

    /// Story E4-08's acceptance on `atelier-products`, whose QR code is
    /// fitted: its scene's code, drawn over the page v5 prints, changes no
    /// dot, and that page, dithered as its record says, has the record's
    /// bytes. Drawn over the page v5 prints without the code, it gives the
    /// page with it: so the white square of 100 by 100 dots from dot 4, its
    /// 21 modules and 2 of quiet zone on each side 4 dots each, is v5's to
    /// the dot.
    #[test]
    fn the_fitted_qr_code_of_atelier_products_prints_its_record() {
        let folder = fixtures("v6/converted");
        let document = validated(read_json(&folder.join("atelier-products.mbs.json")));
        let record = read_json(&folder.join("atelier-products.thermal.json"))["editor"].clone();
        let full = v5_page(&document, "page-1", "thermal");
        let (scene, _) =
            build_page_partial_by_id(&document, "page-1", "thermal", &SceneOptions::default())
                .unwrap();
        let mut over = Dots {
            width: full.width,
            height: full.height,
            pixels: full.pixels.clone(),
        };
        draw_codes(&scene, &mut over);
        assert!(over.pixels == full.pixels);
        let printed = GrayRaster {
            width: over.width,
            height: over.height,
            pixels: over.pixels,
        };
        assert_eq!(record["dither"], "Auto");
        let mono = printed
            .dither(mb_studio_render::v5::raster::Dither::Auto)
            .unwrap();
        assert_eq!(
            json!({
                "width": mono.width,
                "height": mono.height,
                "black": mono.pixels.iter().filter(|&&dot| dot == 1).count(),
                "sha256": format!("{:x}", Sha256::digest(mono.pack_msb().unwrap())),
            }),
            json!({
                "width": record["width"],
                "height": record["height"],
                "black": record["black"],
                "sha256": record["sha256"],
            })
        );
        let (differ, scene, _) = differences(&document, "page-1", "thermal");
        assert!(differ.is_empty(), "{} dots differ", differ.len());
        // The square is on dots 4 to 104 both ways, the modules on 12 to 96.
        let code = code_groups(&scene)[0];
        let (columns, rows, _) = grid(code);
        let dot = |micrometres: f64| scene_support::codes::dot(micrometres, 203);
        assert_eq!((dot(columns[0]), dot(*columns.last().unwrap())), (12, 96));
        assert_eq!((dot(rows[0]), dot(*rows.last().unwrap())), (12, 96));
    }

    /// The other converted labels' QR codes, `{{qr}}` at level M, which are
    /// not fitted and whose npm matrix is the `qrcode` crate's, print v5's
    /// dots.
    #[test]
    fn the_converted_labels_codes_print_v5_s_dots() {
        for name in ["example-label", "product-label"] {
            let document = validated(read_json(
                &fixtures("v6/converted").join(format!("{name}.mbs.json")),
            ));
            let page = document.pages[0].id.to_string();
            let (differ, scene, _) = differences(&document, &page, "thermal");
            assert_eq!(code_groups(&scene).len(), 1, "{name}");
            assert!(differ.is_empty(), "{name}: {} dots differ", differ.len());
        }
    }

    /// Every symbology, with and without its line, in boxes from ordinary
    /// to too small for their modules or their line, partly off the page,
    /// translucent, light and dark, and QR codes fitted and not, over ink
    /// and not, at 203 and 300 dpi, all print v5's dots. The unfitted QR
    /// codes' data are those whose npm matrix is the `qrcode` crate's.
    #[test]
    fn every_kind_of_code_prints_v5_s_dots() {
        let boxes = [
            transform(2000, 2000, 30000, 10000),
            transform(1234, 4321, 23457, 7777),
            // Narrower than the modules: one dot each, past the box.
            transform(20000, 3000, 5000, 8000),
            // Lower than a glyph, and narrower than a cell.
            transform(3000, 30000, 20000, 900),
            transform(50000, 5000, 600, 6000),
            transform(-3000, 15000, 20000, 9000),
            transform(30000, 20000, 1, 1),
        ];
        let barcodes = [
            ("code128", "MB-0042"),
            ("code39", "MB-42"),
            ("ean13", "5901234123457"),
            ("upc-a", "036000291452"),
        ];
        let qr_data = [
            ("{{qr}}", "M"),
            ("https://makersbrain.com/q", "Q"),
            ("https://makersbrain.com/h", "H"),
        ];
        let mut pages = Vec::new();
        for dpi in [203, 300] {
            for (index, place) in boxes.iter().enumerate() {
                for (symbology, data) in barcodes {
                    for human_readable in [true, false] {
                        let mut barcode = json!({
                            "id": "b", "type": "barcode", "transform": place,
                            "data": data, "symbology": symbology,
                            "humanReadable": human_readable
                        });
                        if index % 2 == 1 {
                            barcode["opacity"] = json!(700);
                            barcode["color"] = json!("#202020");
                        }
                        if index == 2 {
                            barcode["color"] = json!("#C0C0C0");
                        }
                        pages.push((dpi, vec![barcode]));
                    }
                }
                for (data, level) in qr_data {
                    for (fit, quiet_zone) in [(false, 4), (false, 0), (false, 16), (true, 2)] {
                        let mut qr = json!({
                            "id": "q", "type": "qr-code", "transform": place,
                            "data": data, "errorCorrection": level,
                            "fitToBox": fit, "quietZone": quiet_zone
                        });
                        if index % 2 == 1 {
                            qr["opacity"] = json!(600);
                        }
                        if index == 2 {
                            qr["color"] = json!("#C0C0C0");
                        }
                        if index == 3 {
                            qr["color"] = json!("#7F7F7F");
                        }
                        // A fitted code too small for its modules is refused
                        // by both.
                        let under = json!({
                            "id": "ink", "type": "rectangle",
                            "transform": transform(0, 0, 60000, 40000),
                            "fill": {"type": "solid", "color": "#404040"}
                        });
                        pages.push((dpi, vec![under, qr.clone()]));
                        pages.push((dpi, vec![qr]));
                    }
                }
            }
        }
        let mut checked = 0;
        for (dpi, elements) in pages {
            let document = validated(page_of(json!(elements), output(Some(dpi))));
            let qr_too_small = build_page_by_id(&document, "p", "o", &SceneOptions::default())
                .is_err_and(|error| error.code == SceneErrorCode::QrTooSmall);
            if qr_too_small {
                let options = ProjectOptions {
                    thermal: true,
                    ..ProjectOptions::default()
                };
                assert!(project_page(&document, "p", "o", &options).is_err());
                continue;
            }
            let (differ, _, _) = differences(&document, "p", "o");
            assert!(
                differ.is_empty(),
                "{dpi} dpi, {}: {} dots differ, first {:?}",
                serde_json::to_string(&elements).unwrap(),
                differ.len(),
                &differ[..differ.len().min(5)]
            );
            checked += 1;
        }
        assert!(checked > 250, "{checked}");
    }
}
