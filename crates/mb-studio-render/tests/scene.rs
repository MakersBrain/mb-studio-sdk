// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-04: `scene::build_page`, the scene of one page. Every page of the
//! five valid documents of `fixtures/v6/valid` builds the scene that
//! `fixtures/scene/valid/` holds, and each rule of the module documentation
//! holds on a small document. `tests/scene_corpus.rs` does the same for the
//! converted goldens of the corpus, and `tests/scene_text.rs` holds the text
//! frames that story E4-12 draws.
#![cfg(all(feature = "model", feature = "v5"))]

mod scene_support;

use std::path::Path;

use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{
    Cap, Clip, Colour, DEFAULT_MITER_LIMIT, Dither, FillRule, Fit, Geometry, Group, Item, Join,
    MAX_COORDINATE, MAX_PLACEMENTS, PageScene, Paint, PathCommand, Pattern, PixelSize, Point,
    RasterHint, Rect, SceneError, SceneErrorCode, SceneOptions, Shape, Size, Spot, SpotRole,
    Spread, Stop, Stroke, Tile, Transform, Trim, build_page, build_page_by_id, build_page_partial,
    build_page_partial_by_id,
};
use mb_studio_render::template::{Options, materialize_zone_batch};
use serde_json::{Value, json};

#[cfg(feature = "text-layout")]
use scene_support::check_set;
#[cfg(not(feature = "text-layout"))]
use scene_support::check_set_but_text;
use scene_support::{Named, fixture, fixture_folder, read_documents};

fn valid_documents() -> Vec<Named> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/v6/valid");
    let documents = read_documents(&folder, ".json");
    let names: Vec<&str> = documents.iter().map(|named| named.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "label-thermal",
            "leaflet-a5",
            "price-tags-batch",
            "shape-sampler-sheets",
            "sticker-print-and-cut"
        ]
    );
    documents
}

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

fn colour(hex: &str) -> Colour {
    Colour::from_hex(hex).unwrap()
}

/// `price-tags-batch.json` with its name, element 0, mixing the bitmap face
/// (a font of its own, font 1) with its outline face: "Mug, " in `f-sans`,
/// then "cup" in the bitmap face (run 1).
fn mixed_tags() -> StudioDocument {
    let mut value = read_value("price-tags-batch.json");
    value["fonts"].as_array_mut().unwrap().push(json!({
        "id": "f-bitmap", "family": "Built-in 8x8", "weight": 400, "style": "normal",
        "source": { "builtin": "bitmap-8x8" },
    }));
    value["stories"][0]["text"] = json!("Mug, cup");
    value["stories"][0]["runs"] =
        json!([{ "text": "Mug, " }, { "text": "cup", "font": "f-bitmap" }]);
    validated(value)
}

/// The groups at the top of a scene: one per element drawn.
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

/// A build that cannot lay text out, the crate archive's, holds every item
/// but the text frames' to the fixtures, which a build with `text-layout`
/// writes (story E4-12).
#[test]
fn every_page_of_the_valid_documents_builds_its_fixture_scene() {
    #[cfg(feature = "text-layout")]
    check_set("valid", &valid_documents());
    #[cfg(not(feature = "text-layout"))]
    check_set_but_text("valid", &valid_documents());
}

#[test]
fn a_scene_reads_back_from_its_json_form_and_builds_the_same_on_two_runs() {
    for named in valid_documents() {
        let first = fixture(&named);
        let second = fixture(&named);
        for (page, again) in first.pages.iter().zip(&second.pages) {
            let text = page.scene.to_json();
            assert_eq!(text, again.scene.to_json(), "{}", named.name);
            let read = PageScene::from_json(&text).unwrap();
            assert_eq!(read, page.scene, "{} page {}", named.name, page.page);
        }
    }
    assert!(fixture_folder("valid").is_dir());
}

/// A small scene and its JSON text, which the fixtures and every reader of
/// them rely on: a change to this text is a change to the scene's JSON form.
#[test]
fn the_json_form_is_stable() {
    let red = colour("#ff000080");
    let spot = Colour {
        rgba: [255, 0, 255, 255],
        spot: Some(Box::new(Spot {
            swatch: "sw-cut".into(),
            name: "CutContour".into(),
            role: SpotRole::Cut,
        })),
    };
    let bounds = Rect {
        x: 1000.0,
        y: 2000.0,
        width: 3000.0,
        height: 4000.0,
    };
    let scene = PageScene {
        size: Size {
            width: 50000.0,
            height: 30000.0,
        },
        trim: Trim::Round,
        bleed: 2000.0,
        dpi: Some(203),
        background: Some(Paint::Axial {
            start: Point {
                x: -2000.0,
                y: 32000.0,
            },
            end: Point {
                x: 52000.0,
                y: -2000.0,
            },
            stops: vec![
                Stop {
                    offset: 0,
                    colour: red.clone(),
                },
                Stop {
                    offset: 1000,
                    colour: spot.clone(),
                },
            ],
            spread: Spread::Pad,
        }),
        items: vec![
            Item::Group(Group {
                element: Some(0),
                locked: true,
                transform: Some(Transform::Rotate {
                    millidegrees: 15000,
                    centre: bounds.centre(),
                }),
                clip: Some(Clip::Rect(bounds)),
                code: None,
                opacity: None,
                items: vec![Item::Shape(Shape {
                    bounds,
                    geometry: Geometry::Path {
                        commands: vec![
                            PathCommand::MoveTo(Point { x: 1.0, y: 2.0 }),
                            PathCommand::QuadTo(Point { x: 3.0, y: 4.0 }, Point { x: 5.0, y: 6.5 }),
                            PathCommand::Close,
                        ],
                        fill_rule: FillRule::Evenodd,
                    },
                    fill: Some(Paint::Solid { colour: spot }),
                    stroke: Some(Stroke {
                        paint: Paint::Pattern {
                            pattern: Pattern::Grid,
                            foreground: red,
                            background: colour("#ffffff"),
                            tile: Tile {
                                origin: Point {
                                    x: 1000.0,
                                    y: 6000.0,
                                },
                                size: 500.0,
                                marks: vec![
                                    PathCommand::MoveTo(Point { x: 0.0, y: 0.0 }),
                                    PathCommand::LineTo(Point { x: 500.0, y: 0.0 }),
                                    PathCommand::LineTo(Point { x: 500.0, y: 50.0 }),
                                    PathCommand::Close,
                                ],
                            },
                        },
                        width: 300.0,
                        dash: vec![3000.0, 2000.0],
                        dash_offset: 0.0,
                        cap: Cap::Round,
                        join: Join::Bevel,
                        miter_limit: DEFAULT_MITER_LIMIT,
                    }),
                    alpha: 240,
                })],
            }),
            Item::Group(Group {
                element: Some(1),
                locked: false,
                transform: None,
                clip: None,
                code: None,
                opacity: None,
                items: vec![Item::Image(mb_studio_render::scene::Image {
                    bounds,
                    resource: "ab".into(),
                    pixels: PixelSize {
                        width: 40,
                        height: 30,
                    },
                    source: Rect {
                        x: 10.0,
                        y: 7.5,
                        width: 20.0,
                        height: 15.0,
                    },
                    target: Rect {
                        x: -166.667,
                        y: 2000.0,
                        width: 5333.333,
                        height: 4000.0,
                    },
                    fit: Fit::Cover,
                    hint: Some(RasterHint {
                        dither: Some(Dither::FloydSteinberg),
                        threshold: None,
                        invert: true,
                    }),
                    alpha: 1000,
                })],
            }),
        ],
        embedded: Vec::new(),
        left_out: Vec::new(),
    };
    let expected = json!({
        "size": {"width": 50000.0, "height": 30000.0},
        "trim": {"shape": "round"},
        "bleed": 2000.0,
        "dpi": 203,
        "background": {
            "type": "axial",
            "start": {"x": -2000.0, "y": 32000.0},
            "end": {"x": 52000.0, "y": -2000.0},
            "stops": [
                {"offset": 0, "colour": "#ff000080"},
                {"offset": 1000, "colour": {
                    "rgba": "#ff00ff",
                    "spot": {"swatch": "sw-cut", "name": "CutContour", "role": "cut"}
                }}
            ],
            "spread": "pad"
        },
        "items": [
            {
                "type": "group",
                "element": 0,
                "locked": true,
                "transform": {"kind": "rotate", "millidegrees": 15000, "centre": {"x": 2500.0, "y": 4000.0}},
                "clip": {"kind": "rect", "x": 1000.0, "y": 2000.0, "width": 3000.0, "height": 4000.0},
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 1000.0, "y": 2000.0, "width": 3000.0, "height": 4000.0},
                    "geometry": {
                        "kind": "path",
                        "commands": [
                            {"M": {"x": 1.0, "y": 2.0}},
                            {"Q": [{"x": 3.0, "y": 4.0}, {"x": 5.0, "y": 6.5}]},
                            "Z"
                        ],
                        "fillRule": "evenodd"
                    },
                    "fill": {"type": "solid", "colour": {
                        "rgba": "#ff00ff",
                        "spot": {"swatch": "sw-cut", "name": "CutContour", "role": "cut"}
                    }},
                    "stroke": {
                        "paint": {
                            "type": "pattern",
                            "pattern": "grid",
                            "foreground": "#ff000080",
                            "background": "#ffffff",
                            "tile": {
                                "origin": {"x": 1000.0, "y": 6000.0},
                                "size": 500.0,
                                "marks": [
                                    {"M": {"x": 0.0, "y": 0.0}},
                                    {"L": {"x": 500.0, "y": 0.0}},
                                    {"L": {"x": 500.0, "y": 50.0}},
                                    "Z"
                                ]
                            }
                        },
                        "width": 300.0,
                        "dash": [3000.0, 2000.0],
                        "cap": "round",
                        "join": "bevel"
                    },
                    "alpha": 240
                }]
            },
            {
                "type": "group",
                "element": 1,
                "items": [{
                    "type": "image",
                    "bounds": {"x": 1000.0, "y": 2000.0, "width": 3000.0, "height": 4000.0},
                    "resource": "ab",
                    "pixels": {"width": 40, "height": 30},
                    "source": {"x": 10.0, "y": 7.5, "width": 20.0, "height": 15.0},
                    "target": {"x": -166.667, "y": 2000.0, "width": 5333.333, "height": 4000.0},
                    "fit": "cover",
                    "hint": {"dither": "floyd-steinberg", "invert": true},
                    "alpha": 1000
                }]
            }
        ]
    });
    let text = scene.to_json();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), expected);
    // Fields in the order the types declare them, indented by two spaces,
    // ended by a line feed (`json!` sorts its keys, so it shows none of it).
    assert!(text.starts_with(
        "{\n  \"size\": {\n    \"width\": 50000.0,\n    \"height\": 30000.0\n  },\n  \"trim\""
    ));
    assert!(text.contains("\"type\": \"group\",\n      \"element\": 0,\n      \"locked\": true,"));
    assert!(text.ends_with("}\n") && !text.ends_with("\n\n"));
    assert_eq!(PageScene::from_json(&text).unwrap(), scene);
}

/// A colour keeps its alpha, and a gradient background keeps its stops,
/// their alphas and spot channels unchanged, laid out in the bleed box as the
/// canvas lays out a shape's gradient in its box (story E4-06): this page
/// has no bleed, so from the perpendicular through its bottom-left corner to
/// the one through its top-right corner, at 30 degrees clockwise from up.
#[test]
fn a_colour_with_alpha_and_a_gradient_background_reach_the_scene_unchanged() {
    let mut value = read_value("label-thermal.json");
    value["swatches"] = json!([
        {"id": "sw-gold", "name": "Gold", "color": "#C9A227"},
        {"id": "sw-white", "name": "White ink", "color": "#FFFFFF", "spot": {"name": "White", "role": "white"}}
    ]);
    value["pages"][0]["background"] = json!({
        "type": "linear",
        "angle": 30000,
        "stops": [
            {"offset": 0, "color": "#FF000080"},
            {"offset": 400, "color": {"swatch": "sw-gold"}},
            {"offset": 1000, "color": {"swatch": "sw-white"}}
        ]
    });
    value["pages"][0]["elements"][0]["fill"] = json!({"type": "solid", "color": "#11223344"});
    let document = validated(value);
    let (scene, _) =
        build_page_partial_by_id(&document, "p1", "o-m110", &SceneOptions::default()).unwrap();
    assert_eq!(
        scene.background,
        Some(Paint::Axial {
            start: Point {
                x: 12_254.809,
                y: 37_075.318
            },
            end: Point {
                x: 37_745.191,
                y: -7_075.318
            },
            spread: Spread::Pad,
            stops: vec![
                Stop {
                    offset: 0,
                    colour: Colour {
                        rgba: [0xff, 0, 0, 0x80],
                        spot: None
                    },
                },
                Stop {
                    offset: 400,
                    colour: Colour {
                        rgba: [0xc9, 0xa2, 0x27, 0xff],
                        spot: None
                    },
                },
                Stop {
                    offset: 1000,
                    colour: Colour {
                        rgba: [0xff, 0xff, 0xff, 0xff],
                        spot: Some(Box::new(Spot {
                            swatch: "sw-white".into(),
                            name: "White".into(),
                            role: SpotRole::White,
                        })),
                    },
                },
            ],
        })
    );
    let Item::Shape(border) = &groups(&scene)[0].items[0] else {
        panic!("the border is a shape");
    };
    assert_eq!(
        border.fill,
        Some(Paint::Solid {
            colour: Colour {
                rgba: [0x11, 0x22, 0x33, 0x44],
                spot: None
            }
        })
    );
}

/// The projection refuses a page whose background is not a solid paint with
/// `project.unsupported`; the scene draws it.
#[cfg(feature = "v5")]
#[test]
fn the_scene_builds_a_page_the_projection_refuses() {
    use mb_studio_render::project::{ProjectErrorCode, ProjectOptions, project_page};

    let mut value = read_value("label-thermal.json");
    value["pages"][0]["background"] = json!({
        "type": "radial",
        "stops": [{"offset": 0, "color": "#FFFFFF"}, {"offset": 1000, "color": "#00000080"}]
    });
    let document = validated(value);
    let refused = project_page(&document, "p1", "o-m110", &ProjectOptions::default()).unwrap_err();
    assert_eq!(refused.code, ProjectErrorCode::Unsupported);
    let (scene, _) =
        build_page_partial_by_id(&document, "p1", "o-m110", &SceneOptions::default()).unwrap();
    // From the page's centre to its farthest corner, a circle (story E4-06).
    let Some(Paint::Elliptical {
        centre,
        radius_x,
        radius_y,
        focus,
        spread: Spread::Pad,
        ..
    }) = scene.background
    else {
        panic!("{:?}", scene.background);
    };
    assert_eq!(
        centre,
        Point {
            x: 25000.0,
            y: 15000.0
        }
    );
    assert_eq!(focus, centre);
    assert_eq!(
        (radius_x, radius_y),
        (
            Point {
                x: 29_154.759,
                y: 0.0
            },
            Point {
                x: 0.0,
                y: 29_154.759
            }
        )
    );
}

#[test]
fn what_the_scene_does_not_draw_yet_is_an_error_of_its_own() {
    // The label's title, element 2, is in the bitmap face, which the scene
    // draws in every build (story E4-11), as it draws the QR code and the
    // barcode after it (story E4-08): nothing is pending.
    let document = validated(read_value("label-thermal.json"));
    build_page_by_id(&document, "p1", "o-m110", &SceneOptions::default()).unwrap();
    // The price tags' name, element 0, made to mix the bitmap face with its
    // outline face; the price, in the outline face, and the barcode follow.
    // A build that lays text out draws the name (story E4-51), "Mug, " as a
    // glyph run and "cup" as cells, and the price (story E4-12).
    let document = mixed_tags();
    #[cfg(feature = "text-layout")]
    {
        let scene = build_page_by_id(&document, "tag", "o-m110", &SceneOptions::default()).unwrap();
        let groups = groups(&scene);
        let runs: Vec<&str> = groups[0]
            .items
            .iter()
            .filter_map(|item| match item {
                Item::GlyphRun(run) => Some(run.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(runs, ["Mug, "]);
        let cells: usize = groups[0]
            .items
            .iter()
            .map(|item| match item {
                Item::BitmapText(text) => text.cells.len(),
                _ => 0,
            })
            .sum();
        assert_eq!(cells, 3);
        assert!(!groups[1].items.is_empty());
        assert_eq!(groups[2].items.len(), 1);
    }
    // A build that cannot lay text out, the crate archive's, leaves both
    // text frames pending, `scene.text_pending`: one of what the scene does
    // not draw yet, an error of its own.
    #[cfg(not(feature = "text-layout"))]
    {
        let error =
            build_page_by_id(&document, "tag", "o-m110", &SceneOptions::default()).unwrap_err();
        assert_eq!(
            error,
            SceneError {
                code: SceneErrorCode::TextPending,
                page: Some(0),
                element: Some(0),
                dots: None,
            }
        );
        assert!(error.code.is_pending());
        assert_eq!(error.code.as_str(), "scene.text_pending");
        assert_eq!(
            error.to_string(),
            "scene.text_pending: The scene does not draw text yet. (page 0, element 0)"
        );
        let (scene, pending) =
            build_page_partial_by_id(&document, "tag", "o-m110", &SceneOptions::default()).unwrap();
        let codes: Vec<_> = pending
            .iter()
            .map(|error| (error.element.unwrap(), error.code))
            .collect();
        assert_eq!(
            codes,
            [
                (0, SceneErrorCode::TextPending),
                (1, SceneErrorCode::TextPending)
            ]
        );
        // Each undrawn element keeps its group, empty, in paint order, and a
        // text frame that is not `auto-height` its clip.
        let groups = groups(&scene);
        let elements: Vec<_> = groups.iter().map(|group| group.element).collect();
        assert_eq!(elements, [Some(0), Some(1), Some(2)]);
        assert!(groups[0].items.is_empty());
        assert_eq!(
            groups[0].clip,
            Some(Clip::Rect(Rect {
                x: 2000.0,
                y: 1500.0,
                width: 36000.0,
                height: 7000.0
            }))
        );
        assert_eq!(groups[2].items.len(), 1);
    }

    // The sampler's front page has a placed SVG and a polygon, which the
    // scene draws (stories E4-07 and E4-05): nothing is pending.
    let document = validated(read_value("shape-sampler-sheets.json"));
    build_page_by_id(&document, "front", "o-front-pdf", &SceneOptions::default()).unwrap();
    let (_, pending) =
        build_page_partial_by_id(&document, "front", "o-front-pdf", &SceneOptions::default())
            .unwrap();
    assert!(pending.is_empty(), "{pending:?}");

    // Text along a path is drawn (story E4-13), along the flourish, its
    // first edge sloping down by 0.465 degrees, neither turned by the frame
    // nor clipped to its box; a build that cannot lay text out leaves it
    // pending, as any text frame.
    let mut value = read_value("sticker-print-and-cut.json");
    value["pages"][0]["elements"][1]["path"] = json!({"element": "flourish"});
    value["pages"][0]["elements"][1]["transform"]["rotation"] = json!(30_000);
    let document = validated(value);
    #[cfg(feature = "text-layout")]
    {
        let scene =
            build_page_by_id(&document, "sticker", "o-pdf", &SceneOptions::default()).unwrap();
        let Item::Group(group) = &scene.items[1] else {
            panic!("not a group");
        };
        assert_eq!((group.transform, group.clip.clone()), (None, None));
        let [Item::GlyphRun(run)] = group.items.as_slice() else {
            panic!("{:?}", group.items);
        };
        assert_eq!(run.text, "Handmade");
        assert_eq!(run.glyphs.len(), 8);
        // Its last two characters turn the flourish's end and run back
        // along its lower edge, upside down, as Chromium sets them.
        let turns: Vec<i64> = run.glyphs.iter().map(|glyph| glyph.rotation).collect();
        assert_eq!(turns, [465, 465, 465, 465, 465, 465, 180_064, 180_064]);
        assert_eq!(run.glyphs[0].x, 15_000.0);
    }
    #[cfg(not(feature = "text-layout"))]
    {
        let error =
            build_page_by_id(&document, "sticker", "o-pdf", &SceneOptions::default()).unwrap_err();
        assert_eq!(error.code, SceneErrorCode::TextPending);
        assert_eq!(error.element, Some(1));
    }
}

/// A document whose profile outputs only its large page, with printable
/// bounds that fit it, and a small second page with two zones. `validate`
/// checks the printable bounds only against the pages the profile outputs.
fn two_sizes() -> StudioDocument {
    validated(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "two-sizes",
        "title": "Two sizes",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [
            {"id": "large", "size": {"width": 100000, "height": 100000}, "elements": []},
            {
                "id": "small",
                "size": {"width": 60000, "height": 30000},
                "zones": [
                    {"id": "left", "bounds": {"x": 0, "y": 0, "width": 30000, "height": 30000}},
                    {"id": "right", "bounds": {"x": 30000, "y": 0, "width": 30000, "height": 30000}}
                ],
                "elements": [
                    {
                        "id": "mark",
                        "type": "rectangle",
                        "transform": {"x": 1000, "y": 1000, "width": 5000, "height": 5000},
                        "constraints": {"zone": "left"},
                        "fill": {"type": "solid", "color": "#000000"}
                    }
                ]
            }
        ],
        "stories": [],
        "fonts": [],
        "resources": [],
        "data": {"fields": [{"key": "name"}], "derived": [], "records": []},
        "outputs": [
            {
                "id": "large-only",
                "name": "Large page",
                "kind": "thermal",
                "colour": {"space": "mono"},
                "dpi": 203,
                "pages": ["large"],
                "media": {"printableBounds": {"x": 0, "y": 0, "width": 90000, "height": 90000}}
            }
        ]
    }))
}

#[test]
fn every_page_is_held_to_its_profile_printable_bounds_zone_batch_pages_included() {
    let document = two_sizes();
    let options = SceneOptions::default();
    assert!(build_page_by_id(&document, "large", "large-only", &options).is_ok());
    let error = build_page_by_id(&document, "small", "large-only", &options).unwrap_err();
    assert_eq!(
        error,
        SceneError {
            code: SceneErrorCode::PrintableBounds,
            page: Some(1),
            element: None,
            dots: None,
        }
    );
    // No profile outputs the zone page, so the batch keeps the default
    // profile, now listing the batch page, whose document is not validated
    // again (E3-04 left its printable bounds unchecked).
    let records = vec![std::collections::BTreeMap::new(); 3];
    let batch = materialize_zone_batch(
        &document,
        &records,
        &["left".to_owned(), "right".to_owned()],
        Options::default(),
    )
    .unwrap();
    assert_eq!(batch.len(), 2);
    for page in &batch {
        assert_eq!(page.outputs.len(), 1);
        let page_id = page.pages[0].id.as_str();
        let error = build_page_by_id(page, page_id, "large-only", &options).unwrap_err();
        assert_eq!(error.code, SceneErrorCode::PrintableBounds);
    }
    // Without printable bounds the same batch pages build: two marks on the
    // first, one per record, each from its zone's origin.
    let mut value = serde_json::to_value(&document).unwrap();
    value["outputs"][0].as_object_mut().unwrap().remove("media");
    let document = validated(value);
    let batch = materialize_zone_batch(
        &document,
        &records,
        &["left".to_owned(), "right".to_owned()],
        Options::default(),
    )
    .unwrap();
    let page_id = batch[0].pages[0].id.as_str();
    let scene = build_page_by_id(&batch[0], page_id, "large-only", &options).unwrap();
    let lefts: Vec<f64> = groups(&scene)
        .iter()
        .map(|group| match &group.items[0] {
            Item::Shape(shape) => shape.bounds.x,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(lefts, [1000.0, 31000.0]);
}

#[test]
fn unknown_pages_and_profiles_are_refused() {
    let document = validated(read_value("label-thermal.json"));
    let options = SceneOptions::default();
    let error = build_page_by_id(&document, "nope", "o-m110", &options).unwrap_err();
    assert_eq!(error.code, SceneErrorCode::UnknownPage);
    assert_eq!(error.page, None);
    let error = build_page_by_id(&document, "p1", "nope", &options).unwrap_err();
    assert_eq!(error.code, SceneErrorCode::UnknownProfile);
    assert_eq!(error.page, Some(0));
    // Neither: the page is looked for first, as `build_page` looks for it.
    let neither = SceneError {
        code: SceneErrorCode::UnknownPage,
        page: None,
        element: None,
        dots: None,
    };
    let error = build_page_by_id(&document, "nope", "nope", &options).unwrap_err();
    assert_eq!(error, neither);
    let error = build_page_partial_by_id(&document, "nope", "nope", &options).unwrap_err();
    assert_eq!(error, neither);
    let error = build_page_partial_by_id(&document, "p1", "nope", &options).unwrap_err();
    assert_eq!(error.code, SceneErrorCode::UnknownProfile);
    assert_eq!(error.page, Some(0));
}

/// A page of the shapes the scene draws: a rotated rectangle in a group
/// whose zone it takes and which a second zone clones, a hidden and a locked
/// group, a dotted line and a 3D box whose faces have their own fills.
#[test]
fn the_builder_walks_groups_zones_rotation_and_paths_as_the_module_says() {
    let document = validated(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "walk",
        "title": "Walk",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [{
            "id": "page",
            "size": {"width": 80000, "height": 40000},
            "bleed": 1500,
            "trim": {"shape": "rectangle", "cornerRadius": 3000},
            "zones": [
                {"id": "front", "bounds": {"x": 0, "y": 0, "width": 40000, "height": 40000}},
                {"id": "back", "bounds": {"x": 40000, "y": 0, "width": 40000, "height": 40000}, "cloneOf": "front"}
            ],
            "elements": [
                {
                    "id": "turned",
                    "type": "rectangle",
                    "transform": {"x": 2000, "y": 3000, "width": 10000, "height": 6000, "rotation": -90000},
                    "opacity": 500,
                    "cornerRadius": 1000,
                    "fill": {"type": "solid", "color": "#336699"}
                },
                {
                    "id": "gone",
                    "type": "ellipse",
                    "transform": {"x": 0, "y": 0, "width": 1000, "height": 1000},
                    "fill": {"type": "solid", "color": "#000000"}
                },
                {
                    "id": "rule",
                    "type": "line",
                    "transform": {"x": 1000, "y": 20000, "width": 30000, "height": 2},
                    "locked": false,
                    "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 400, "dash": "dotted", "cap": "round"}
                },
                {
                    "id": "box",
                    "type": "path",
                    "transform": {"x": 10000, "y": 25000, "width": 10000, "height": 10000},
                    "commands": [
                        {"kind": "M", "values": [0, 0]}, {"kind": "L", "values": [1, 0]}, {"kind": "Z"},
                        {"kind": "M", "values": [0, 1]}, {"kind": "C", "values": [0.5, 0.5, 0.25, 0.75, 1, 1]},
                        {"kind": "M", "values": [0.5, 0.5]}, {"kind": "Q", "values": [0.1, 0.2, 0.3, 0.4]}
                    ],
                    "fill": {"type": "solid", "color": "#FF0000"},
                    "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 200},
                    "generator": {
                        "kind": "box3d", "perspective": "one-point",
                        "vanishing": [{"x": 500, "y": -500}], "depth": 1000,
                        "faceFills": ["#111111", "#22222280"]
                    }
                },
                {"id": "zoned", "type": "group", "transform": {"x": 2000, "y": 3000, "width": 10000, "height": 6000}, "opacity": 800, "constraints": {"zone": "front"}, "children": ["turned"]},
                {"id": "hidden", "type": "group", "transform": {"x": 0, "y": 0, "width": 1000, "height": 1000}, "visible": false, "children": ["gone"]},
                {"id": "fixed", "type": "group", "transform": {"x": 0, "y": 0, "width": 40000, "height": 40000}, "locked": true, "children": ["rule", "box"]}
            ]
        }],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "pdf", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}]
    }));
    let scene = build_page_by_id(
        &document,
        "page",
        "pdf",
        &SceneOptions {
            dpi: Some(300),
            ..SceneOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        scene.trim,
        Trim::Rectangle {
            corner_radius: 3000.0
        }
    );
    assert_eq!(scene.bleed, 1500.0);
    assert_eq!(scene.dpi, Some(300));
    assert_eq!(
        scene.bleed_box(),
        Rect {
            x: -1500.0,
            y: -1500.0,
            width: 83000.0,
            height: 43000.0
        }
    );
    let groups = groups(&scene);
    let elements: Vec<_> = groups.iter().map(|group| group.element).collect();
    // The rectangle twice, from the front zone and the back one that clones
    // it; the hidden ellipse not at all; the groups themselves never.
    assert_eq!(elements, [Some(0), Some(0), Some(2), Some(3)]);
    for (group, left) in groups[..2].iter().zip([2000.0, 42000.0]) {
        let bounds = Rect {
            x: left,
            y: 3000.0,
            width: 10000.0,
            height: 6000.0,
        };
        assert_eq!(
            group.transform,
            Some(Transform::Rotate {
                millidegrees: 270_000,
                centre: Point {
                    x: left + 5000.0,
                    y: 6000.0
                },
            })
        );
        assert!(!group.locked);
        assert_eq!(
            group.items,
            [Item::Shape(Shape {
                bounds,
                geometry: Geometry::Rect { radius: 1000.0 },
                fill: Some(Paint::Solid {
                    colour: colour("#336699")
                }),
                stroke: None,
                // 500 times the zone group's 800.
                alpha: 400,
            })]
        );
    }
    assert!(groups[2].locked && groups[3].locked);
    assert_eq!(
        groups[2].items,
        [Item::Shape(Shape {
            bounds: Rect {
                x: 1000.0,
                y: 20000.0,
                width: 30000.0,
                height: 2.0
            },
            geometry: Geometry::Line {
                from: Point {
                    x: 1000.0,
                    y: 20001.0
                },
                to: Point {
                    x: 31000.0,
                    y: 20001.0
                },
            },
            fill: None,
            stroke: Some(Stroke {
                paint: Paint::Solid {
                    colour: colour("#000000")
                },
                width: 400.0,
                dash: vec![600.0, 1400.0],
                dash_offset: 0.0,
                cap: Cap::Round,
                join: Join::Miter,
                miter_limit: DEFAULT_MITER_LIMIT,
            }),
            alpha: 1000,
        })]
    );
    // As the canvas draws a 3D box: the two faces with a face fill, each
    // filled without an outline, then the whole path with the outline and
    // no fill; the third face has no fill, and the path's own fill is not
    // drawn.
    let shapes: Vec<(Option<Paint>, bool, Vec<PathCommand>)> = groups[3]
        .items
        .iter()
        .map(|item| match item {
            Item::Shape(Shape {
                geometry:
                    Geometry::Path {
                        commands,
                        fill_rule: FillRule::Nonzero,
                    },
                fill,
                stroke,
                alpha: 1000,
                ..
            }) => (fill.clone(), stroke.is_some(), commands.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    let at = |x: f64, y: f64| Point {
        x: 10000.0 + x * 10000.0,
        y: 25000.0 + y * 10000.0,
    };
    let faces = [
        vec![
            PathCommand::MoveTo(at(0.0, 0.0)),
            PathCommand::LineTo(at(1.0, 0.0)),
            PathCommand::Close,
        ],
        vec![
            PathCommand::MoveTo(at(0.0, 1.0)),
            PathCommand::CubicTo(at(0.5, 0.5), at(0.25, 0.75), at(1.0, 1.0)),
        ],
        vec![
            PathCommand::MoveTo(at(0.5, 0.5)),
            PathCommand::QuadTo(at(0.1, 0.2), at(0.3, 0.4)),
        ],
    ];
    assert_eq!(
        shapes,
        [
            (
                Some(Paint::Solid {
                    colour: colour("#111111")
                }),
                false,
                faces[0].clone()
            ),
            (
                Some(Paint::Solid {
                    colour: colour("#22222280")
                }),
                false,
                faces[1].clone()
            ),
            (None, true, faces.concat()),
        ]
    );
}

/// Opacity multiplies down the groups innermost first, each product
/// truncated to a whole permille: 333 x 777 / 1000 = 258 (258.741), then
/// 258 x 555 / 1000 = 143 (143.19). Multiplying in another order, without
/// truncating, or rounding gives 142 or 144.
#[test]
fn opacity_is_truncated_at_each_group_as_v5_truncates_it() {
    let document = validated(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "levels",
        "title": "Levels",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [{
            "id": "page",
            "size": {"width": 40000, "height": 40000},
            "elements": [
                {
                    "id": "dot",
                    "type": "ellipse",
                    "transform": {"x": 1000, "y": 1000, "width": 5000, "height": 5000},
                    "opacity": 333,
                    "fill": {"type": "solid", "color": "#000000"}
                },
                {"id": "inner", "type": "group", "transform": {"x": 1000, "y": 1000, "width": 5000, "height": 5000}, "opacity": 777, "children": ["dot"]},
                {"id": "outer", "type": "group", "transform": {"x": 1000, "y": 1000, "width": 5000, "height": 5000}, "opacity": 555, "children": ["inner"]}
            ]
        }],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "pdf", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}]
    }));
    let scene = build_page_by_id(&document, "page", "pdf", &SceneOptions::default()).unwrap();
    let groups = groups(&scene);
    assert_eq!(groups.len(), 1);
    let [Item::Shape(dot)] = groups[0].items.as_slice() else {
        panic!("{:?}", groups[0].items);
    };
    assert_eq!(dot.alpha, 143);
}

/// A rectangle at the bottom of `depth` nested groups, `g0` the innermost,
/// each at `opacity`, the outermost with `outermost`'s fields too.
fn nested(depth: usize, opacity: i64, outermost: &Value) -> StudioDocument {
    let mut elements = vec![json!({
        "id": "dot",
        "type": "rectangle",
        "transform": {"x": 1000, "y": 1000, "width": 5000, "height": 5000},
        "fill": {"type": "solid", "color": "#000000"}
    })];
    for level in 0..depth {
        let child = match level {
            0 => "dot".to_owned(),
            _ => format!("g{}", level - 1),
        };
        let mut group = json!({
            "id": format!("g{level}"),
            "type": "group",
            "transform": {"x": 0, "y": 0, "width": 10000, "height": 10000},
            "opacity": opacity,
            "children": [child]
        });
        if level + 1 == depth {
            for (key, value) in outermost.as_object().unwrap() {
                group[key] = value.clone();
            }
        }
        elements.push(group);
    }
    validated(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "nested",
        "title": "Nested",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [{"id": "page", "size": {"width": 40000, "height": 40000}, "elements": elements}],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "pdf", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}]
    }))
}

/// The rectangle of [`nested`]'s page, drawn: its alpha and its locking.
/// `None` when it is hidden.
fn nested_dot(depth: usize, opacity: i64, outermost: &Value) -> Option<(u16, bool)> {
    let document = nested(depth, opacity, outermost);
    let scene = build_page_by_id(&document, "page", "pdf", &SceneOptions::default()).unwrap();
    let groups = groups(&scene);
    let group = groups.first()?;
    assert_eq!(groups.len(), 1);
    let [Item::Shape(dot)] = group.items.as_slice() else {
        panic!("{:?}", group.items);
    };
    Some((dot.alpha, group.locked))
}

/// v5 multiplies the opacities of an element's 32 nearest groups and no
/// more (`v5/render.rs`, `effective_opacity`), and so does the canvas
/// (mb-studio's `effectiveOpacity`): so does the scene, for the dots
/// backend to blend what v5 blends. Visibility and locking still come
/// through every group.
#[test]
fn opacity_reaches_an_element_through_its_32_nearest_groups() {
    let plain = json!({});
    // Each group at 999 takes one permille off: 1000 x 999 / 1000 = 999,
    // 999 x 999 / 1000 = 998 (998.001), and so on.
    assert_eq!(nested_dot(31, 999, &plain), Some((969, false)));
    assert_eq!(nested_dot(32, 999, &plain), Some((968, false)));
    assert_eq!(nested_dot(33, 999, &plain), Some((968, false)));
    assert_eq!(nested_dot(40, 999, &plain), Some((968, false)));
    // The outermost group's opacity reaches the rectangle at depth 32, not at
    // depth 33; its locking and its visibility reach it at both.
    let half = json!({"opacity": 500, "locked": true});
    assert_eq!(nested_dot(32, 1000, &half), Some((500, true)));
    assert_eq!(nested_dot(33, 1000, &half), Some((1000, true)));
    let hidden = json!({"visible": false});
    assert_eq!(nested_dot(32, 1000, &hidden), None);
    assert_eq!(nested_dot(33, 1000, &hidden), None);
}

/// A chain of 4,999 groups, each in the next, with 5,000 rectangles in the
/// innermost, the outermost locked, naming a zone, and every group at 999
/// (about 1.2 MB): the lock and the zone reach every rectangle, and the
/// opacity of its 32 nearest groups. Each group's visibility, locking and
/// zone are worked out once, and each rectangle's opacity reads 32 groups,
/// so the page builds in milliseconds, where walking each rectangle's whole
/// chain took seconds. The bound here is loose for debug builds; the unit
/// test `a_deep_chain_of_groups_is_walked_once` (`src/scene/build.rs`)
/// counts the work.
#[test]
fn a_deep_chain_of_groups_builds_quickly() {
    const GROUPS: usize = 4_999;
    const LEAVES: usize = 5_000;
    let mut elements: Vec<Value> = (0..LEAVES)
        .map(|leaf| {
            json!({
                "id": format!("leaf{leaf}"),
                "type": "rectangle",
                "transform": {"x": 0, "y": 0, "width": 10, "height": 10},
                "fill": {"type": "solid", "color": "#000000"}
            })
        })
        .collect();
    for level in 0..GROUPS {
        let children: Vec<String> = match level {
            0 => (0..LEAVES).map(|leaf| format!("leaf{leaf}")).collect(),
            _ => vec![format!("g{}", level - 1)],
        };
        let mut group = json!({
            "id": format!("g{level}"),
            "type": "group",
            "transform": {"x": 0, "y": 0, "width": 10, "height": 10},
            "opacity": 999,
            "children": children
        });
        if level + 1 == GROUPS {
            group["locked"] = json!(true);
            group["constraints"] = json!({"zone": "z7"});
        }
        elements.push(group);
    }
    // A valid document, read without `validate`, which takes longer in a
    // debug build than building the scene.
    let document: StudioDocument = serde_json::from_value(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "deep",
        "title": "Deep",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [{
            "id": "p",
            "size": {"width": 100000, "height": 100000},
            "zones": [zone(7, None)],
            "elements": elements
        }],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
    }))
    .unwrap();
    let started = std::time::Instant::now();
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    let took = started.elapsed();
    let groups = groups(&scene);
    assert_eq!(groups.len(), LEAVES);
    for group in groups {
        let [Item::Shape(leaf)] = group.items.as_slice() else {
            panic!("{:?}", group.items);
        };
        // The outermost group's lock and zone, and 32 groups' opacity.
        assert!(group.locked);
        assert_eq!(leaf.bounds.x, 7.0);
        assert_eq!(leaf.alpha, 968);
    }
    assert!(took.as_secs() < 2, "{took:?}");
}

/// Groups that enclose each other in a cycle, which `validate` refuses
/// (rule 3): each group of the cycle passes on what the whole cycle has,
/// as walking up from any of them finds them all, and an element's opacity
/// counts each group once, as the canvas does.
#[test]
fn a_cycle_of_groups_ends_in_an_unvalidated_document() {
    let rectangle = |id: &str| {
        json!({
            "id": id,
            "type": "rectangle",
            "transform": {"x": 0, "y": 0, "width": 10, "height": 10},
            "fill": {"type": "solid", "color": "#000000"}
        })
    };
    let group = |id: &str, children: [&str; 2], extra: Value| {
        let mut group = json!({
            "id": id,
            "type": "group",
            "transform": {"x": 0, "y": 0, "width": 10, "height": 10},
            "children": children
        });
        for (key, value) in extra.as_object().unwrap() {
            group[key] = value.clone();
        }
        group
    };
    // `a` holds `b`, `b` holds `c` and `c` holds `a`, and each holds one
    // rectangle: walking up from `a` meets `c`, then `b`, then `a` again.
    // `a` names a zone and is at 500, `c` names another and is locked.
    let value = |c_visible: bool| {
        json!({
            "format": "makersbrain.studio",
            "version": 6,
            "id": "cycle",
            "title": "Cycle",
            "createdAt": "2026-12-28T10:00:00Z",
            "modifiedAt": "2026-12-28T10:00:00Z",
            "pages": [{
                "id": "p",
                "size": {"width": 100000, "height": 100000},
                "zones": [zone(1, None), zone(2, None)],
                "elements": [
                    rectangle("in-a"),
                    rectangle("in-b"),
                    rectangle("in-c"),
                    group("a", ["in-a", "b"], json!({"opacity": 500, "constraints": {"zone": "z1"}})),
                    group("b", ["in-b", "c"], json!({})),
                    group("c", ["in-c", "a"], json!({"constraints": {"zone": "z2"}, "locked": true, "visible": c_visible}))
                ]
            }],
            "stories": [],
            "fonts": [],
            "resources": [],
            "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
        })
    };
    assert!(validate_value(value(true), Container::Flat, &DocumentLimits::default()).is_err());
    let document: StudioDocument = serde_json::from_value(value(true)).unwrap();
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    let drawn: Vec<(Option<usize>, bool, f64, u16)> = groups(&scene)
        .iter()
        .map(|group| match group.items.as_slice() {
            [Item::Shape(shape)] => (group.element, group.locked, shape.bounds.x, shape.alpha),
            other => panic!("{other:?}"),
        })
        .collect();
    // The nearest zone walking up: from `a` and from `b`, which meets `a`
    // after it, `a`'s; from `c`, its own. Every rectangle is locked by `c`,
    // and at `a`'s 500 once.
    assert_eq!(
        drawn,
        [
            (Some(0), true, 1.0, 500),
            (Some(1), true, 1.0, 500),
            (Some(2), true, 2.0, 500)
        ]
    );
    // A hidden group of the cycle hides every rectangle in it.
    let document: StudioDocument = serde_json::from_value(value(false)).unwrap();
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    assert!(scene.items.is_empty());
}

#[test]
fn an_image_keeps_its_resource_exact_crop_fit_and_hint() {
    let document = validated(read_value("label-thermal.json"));
    let (scene, _) =
        build_page_partial_by_id(&document, "p1", "o-m110", &SceneOptions::default()).unwrap();
    assert_eq!(scene.dpi, Some(203));
    assert_eq!(
        groups(&scene)[1].items,
        [Item::Image(mb_studio_render::scene::Image {
            bounds: Rect {
                x: 3000.0,
                y: 3000.0,
                width: 5000.0,
                height: 5000.0
            },
            resource: "e9d97f0607ac9c11dc93eedaca183e7a4ec1fe76668b551cb3f709f2ac008dec".into(),
            // An 8 by 8 pixel image, its crop from 125 to 875 permille: one
            // pixel in from every edge.
            pixels: PixelSize {
                width: 8,
                height: 8
            },
            source: Rect {
                x: 1.0,
                y: 1.0,
                width: 6.0,
                height: 6.0
            },
            target: Rect {
                x: 3000.0,
                y: 3000.0,
                width: 5000.0,
                height: 5000.0
            },
            fit: Fit::Contain,
            hint: Some(RasterHint {
                dither: Some(Dither::FloydSteinberg),
                threshold: None,
                invert: false
            }),
            alpha: 1000,
        })]
    );
    // An image whose resource the document does not hold names nothing.
    let mut value = read_value("label-thermal.json");
    value["pages"][0]["elements"][1]["resource"] = json!("00".repeat(32));
    let document: StudioDocument = serde_json::from_value(value).unwrap();
    let error = build_page_partial_by_id(&document, "p1", "o-m110", &SceneOptions::default());
    assert_eq!(
        error.unwrap_err(),
        SceneError {
            code: SceneErrorCode::Reference,
            page: Some(0),
            element: Some(1),
            dots: None,
        }
    );
}

#[test]
fn colours_read_and_write_their_hex_text() {
    assert_eq!(colour("#FFaa00").rgba, [255, 170, 0, 255]);
    assert_eq!(colour("#FFaa0080").rgba, [255, 170, 0, 128]);
    assert_eq!(colour("#FFaa00").hex(), "#ffaa00");
    assert_eq!(colour("#FFaa00FF").hex(), "#ffaa00");
    assert_eq!(colour("#ffaa0001").hex(), "#ffaa0001");
    for text in [
        "ffaa00",
        "#ffaa0",
        "#ffaa000",
        "#ffaa00ff00",
        "#ffaa0g",
        "#\u{e9}\u{e9}aa00",
        "",
    ] {
        assert_eq!(Colour::from_hex(text), None, "{text}");
    }
    assert!(serde_json::from_str::<Colour>("\"#12345\"").is_err());
}

/// Story E4-19 draws through a profile the export changed, which is not
/// the document's: the scene takes the profile itself.
#[test]
fn a_page_is_drawn_through_the_profile_it_is_given() {
    let document = validated(read_value("label-thermal.json"));
    let mut profile = document.outputs[0].clone();
    let mut changed: Value = serde_json::to_value(&profile).unwrap();
    changed["id"] = json!("export-copy");
    changed["dpi"] = json!(300);
    profile = serde_json::from_value(changed.clone()).unwrap();
    let options = SceneOptions::default();
    let (scene, pending) = build_page_partial(&document, "p1", &profile, &options).unwrap();
    assert_eq!(scene.dpi, Some(300));
    // The title is drawn in the bitmap face at 300 dpi (story E4-11), the
    // QR code and the barcode on its dots (story E4-08).
    assert!(pending.is_empty());
    assert_eq!(
        build_page(&document, "p1", &profile, &options).unwrap(),
        scene
    );
    // Its printable bounds are held to the page too.
    changed["media"]["printableBounds"] = json!({"x": 0, "y": 0, "width": 50001, "height": 30000});
    let profile = serde_json::from_value(changed).unwrap();
    let error = build_page_partial(&document, "p1", &profile, &options).unwrap_err();
    assert_eq!(
        error,
        SceneError {
            code: SceneErrorCode::PrintableBounds,
            page: Some(0),
            element: None,
            dots: None,
        }
    );
    let error = build_page(&document, "nope", &profile, &options).unwrap_err();
    assert_eq!(error.code, SceneErrorCode::UnknownPage);
}

/// A page with these zones and these rectangles, each in the zone it names.
fn zoned(zones: Vec<Value>, elements: &[&str]) -> StudioDocument {
    validated(zoned_value(zones, elements))
}

/// [`zoned`]'s document, not validated.
fn zoned_value(zones: Vec<Value>, elements: &[&str]) -> Value {
    let elements: Vec<Value> = elements
        .iter()
        .enumerate()
        .map(|(index, zone)| {
            json!({
                "id": format!("e{index}"),
                "type": "rectangle",
                "transform": {"x": 0, "y": 0, "width": 10, "height": 10},
                "constraints": {"zone": zone},
                "fill": {"type": "solid", "color": "#000000"}
            })
        })
        .collect();
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "zoned",
        "title": "Zoned",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [{"id": "p", "size": {"width": 100000, "height": 100000}, "zones": zones, "elements": elements}],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
    })
}

fn zone(index: usize, clone_of: Option<usize>) -> Value {
    let mut zone = json!({
        "id": format!("z{index}"),
        "bounds": {"x": index % 1000, "y": 0, "width": 10, "height": 10}
    });
    if let Some(source) = clone_of {
        zone["cloneOf"] = json!(format!("z{source}"));
    }
    zone
}

/// A chain of 3,200 zones, each cloning the one before (about 250 KB),
/// with one element in the first: each zone's clones are worked out once,
/// so the 3,200 placements take milliseconds where walking each zone's
/// chain took seconds.
#[test]
fn a_long_chain_of_cloned_zones_builds_quickly() {
    let zones = (0..3200)
        .map(|index| zone(index, index.checked_sub(1)))
        .collect();
    let document = zoned(zones, &["z0"]);
    let started = std::time::Instant::now();
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    let took = started.elapsed();
    assert_eq!(scene.items.len(), 3200);
    // In zone order: z0's own origin, then z1, z2 and so on.
    let lefts: Vec<f64> = groups(&scene)
        .iter()
        .take(3)
        .map(|group| match &group.items[0] {
            Item::Shape(shape) => shape.bounds.x,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(lefts, [0.0, 1.0, 2.0]);
    assert!(took.as_secs() < 2, "{took:?}");
}

/// The left edges of the rectangles of a scene, in paint order.
fn lefts(scene: &PageScene) -> Vec<f64> {
    groups(scene)
        .iter()
        .map(|group| match &group.items[0] {
            Item::Shape(shape) => shape.bounds.x,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// A tree of clones whose depth-first order is not the page's order of
/// zones: `z0` is cloned by `z2` and `z3`, `z2` by `z1`, and `z1` by `z4`.
/// Depth first from `z0`, that meets `z2`, `z3`, `z1` and `z4`; v5 draws
/// the element again in every zone that clones its own, in the page's order
/// of zones (`v5/render.rs`, `zone_clones`), and so does the scene.
#[test]
fn clones_are_drawn_in_the_order_of_zones_whatever_their_tree() {
    let zones = vec![
        zone(0, None),
        zone(1, Some(2)),
        zone(2, Some(0)),
        zone(3, Some(0)),
        zone(4, Some(1)),
    ];
    let document = zoned(zones, &["z0", "z2"]);
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    // The first rectangle from every zone; the second from `z2`, then from
    // `z1`, which clones it, and `z4`, which clones `z1`.
    assert_eq!(lefts(&scene), [0.0, 1.0, 2.0, 3.0, 4.0, 2.0, 1.0, 4.0]);
}

/// A loop of clones, which `validate` refuses (rule 3): `z0` clones `z2`,
/// which clones `z1`, which clones `z0`, `z3` clones `z1` and `z4` clones
/// itself. Each zone the loop reaches draws the element once, as v5's walk
/// up each zone's `cloneOf` finds the element's zone once; `z4`'s loop
/// reaches no other zone.
#[test]
fn a_loop_of_clones_ends_in_an_unvalidated_document() {
    let zones = vec![
        zone(0, Some(2)),
        zone(1, Some(0)),
        zone(2, Some(1)),
        zone(3, Some(1)),
        zone(4, Some(4)),
    ];
    let value = zoned_value(zones, &["z0", "z4", "z3"]);
    assert!(validate_value(value.clone(), Container::Flat, &DocumentLimits::default()).is_err());
    let document: StudioDocument = serde_json::from_value(value).unwrap();
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    assert_eq!(lefts(&scene), [0.0, 1.0, 2.0, 3.0, 4.0, 3.0]);
}

/// Five elements in a zone that 1,999 others clone fill the page's 10,000
/// placements; a sixth is refused with `scene.limit`, before its groups
/// are built.
#[test]
fn a_page_holds_at_most_ten_thousand_placements() {
    assert_eq!(MAX_PLACEMENTS, 10_000);
    let zones: Vec<Value> = (0..2000)
        .map(|index| zone(index, (index > 0).then_some(0)))
        .collect();
    let document = zoned(zones.clone(), &["z0"; 5]);
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    assert_eq!(scene.items.len(), MAX_PLACEMENTS);
    let document = zoned(zones, &["z0"; 6]);
    let error = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap_err();
    assert_eq!(
        error,
        SceneError {
            code: SceneErrorCode::Limit,
            page: Some(0),
            element: Some(5),
            dots: None,
        }
    );
    assert_eq!(error.code.as_str(), "scene.limit");
    assert!(!error.code.is_pending());
    let error = build_page_partial_by_id(&document, "p", "o", &SceneOptions::default());
    assert_eq!(error.unwrap_err().code, SceneErrorCode::Limit);
}

/// A path's points are rounded to whole nanometres, so the scene's JSON
/// form reads back exactly; a point more than a thousand kilometres away is
/// refused, though the document is valid: the schema bounds no path
/// coordinate, which is a fraction of its box.
#[test]
fn path_points_are_whole_nanometres_within_a_thousand_kilometres() {
    assert_eq!(MAX_COORDINATE, 1e12);
    let path = |width: u64, values: Value| {
        validated(json!({
            "format": "makersbrain.studio",
            "version": 6,
            "id": "path",
            "title": "Path",
            "createdAt": "2026-12-28T10:00:00Z",
            "modifiedAt": "2026-12-28T10:00:00Z",
            "pages": [{"id": "p", "size": {"width": 30000, "height": 30000}, "elements": [{
                "id": "curve",
                "type": "path",
                "transform": {"x": 1000, "y": 2000, "width": width, "height": 3000},
                "commands": [{"kind": "M", "values": [0, 0]}, {"kind": "L", "values": values}],
                "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 100}
            }]}],
            "stories": [],
            "fonts": [],
            "resources": [],
            "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
        }))
    };
    let document = path(7000, json!([1.0 / 3.0, 0.123_456_789]));
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    let Item::Shape(Shape {
        geometry: Geometry::Path { commands, .. },
        ..
    }) = &groups(&scene)[0].items[0]
    else {
        panic!("{scene:?}");
    };
    assert_eq!(
        commands[1],
        PathCommand::LineTo(Point {
            x: 3333.333,
            y: 2370.37
        })
    );
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
    let refused = SceneError {
        code: SceneErrorCode::OutOfRange,
        page: Some(0),
        element: Some(0),
        dots: None,
    };
    let document = path(7000, json!([2e8, 0]));
    let error = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap_err();
    assert_eq!(error, refused);
    assert_eq!(error.code.as_str(), "scene.out_of_range");
    assert!(!error.code.is_pending());
    // A box 10^8 µm wide: 1000 + 9,999.99999 of its widths is 10^12 µm,
    // a thousand kilometres, and one nanometre more is past it.
    let document = path(100_000_000, json!([9_999.999_99, 0]));
    let scene = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap();
    let Item::Shape(Shape {
        geometry: Geometry::Path { commands, .. },
        ..
    }) = &groups(&scene)[0].items[0]
    else {
        panic!("{scene:?}");
    };
    assert_eq!(
        commands[1],
        PathCommand::LineTo(Point {
            x: MAX_COORDINATE,
            y: 2000.0
        })
    );
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
    let document = path(100_000_000, json!([9_999.999_990_000_01, 0]));
    let error = build_page_by_id(&document, "p", "o", &SceneOptions::default()).unwrap_err();
    assert_eq!(error, refused);
}

/// A page of a document read without `validate`, which bounds every length
/// to 10^8 µm: `width` wide, with `bleed` and a trim of `radius`, a zone
/// whose origin is 1,000 µm short of 10^12, and `element`.
fn far_page(width: i64, bleed: i64, radius: i64, element: &Value) -> StudioDocument {
    serde_json::from_value(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "far",
        "title": "Far",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "pages": [{
            "id": "p",
            "size": {"width": width, "height": 1000},
            "bleed": bleed,
            "trim": {"shape": "rectangle", "cornerRadius": radius},
            "zones": [{"id": "far", "bounds": {"x": 999_999_999_000_i64, "y": 0, "width": 10, "height": 10}}],
            "elements": [element]
        }],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
    }))
    .unwrap()
}

/// Every length and coordinate the scene holds, those it copies from the
/// document as those it computes, is held to [`MAX_COORDINATE`], so that the
/// scene's JSON form reads back exactly whatever the document: at the bound
/// a page builds, and a micrometre past it is refused, on the page or on its
/// element. A valid document never comes near it but through a path.
#[test]
fn every_length_and_coordinate_is_held_to_a_thousand_kilometres() {
    const MAX: i64 = 1_000_000_000_000;
    // In the far zone: `x` past its origin, `width` wide, turned by
    // `rotation` about its centre, with `radius` corners and a `stroke`
    // wide outline.
    let rectangle = |x: i64, width: i64, rotation: i64, radius: i64, stroke: i64| {
        json!({
            "id": "r",
            "type": "rectangle",
            "transform": {"x": x, "y": 0, "width": width, "height": 2, "rotation": rotation},
            "constraints": {"zone": "far"},
            "cornerRadius": radius,
            "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": stroke}
        })
    };
    let line = |width: i64| {
        json!({
            "id": "l",
            "type": "line",
            "transform": {"x": 999, "y": 0, "width": width, "height": 2},
            "constraints": {"zone": "far"},
            "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 100}
        })
    };
    let options = SceneOptions::default();
    // The page's width, bleed and trim radius, the rectangle's corner radius
    // and outline at 10^12 µm; its left edge 1 µm short, so the centre of the
    // box it turns about is at 10^12 µm. The radius is drawn at most half the
    // box's shorter side (story E4-05), 1 µm, once it is within the bound.
    let document = far_page(MAX, MAX, MAX, &rectangle(999, 2, 90_000, MAX, MAX));
    let scene = build_page_by_id(&document, "p", "o", &options).unwrap();
    assert_eq!(scene.size.width, MAX_COORDINATE);
    assert_eq!(scene.bleed, MAX_COORDINATE);
    assert_eq!(
        scene.trim,
        Trim::Rectangle {
            corner_radius: MAX_COORDINATE
        }
    );
    let group = groups(&scene)[0];
    assert_eq!(
        group.transform,
        Some(Transform::Rotate {
            millidegrees: 90_000,
            centre: Point {
                x: MAX_COORDINATE,
                y: 1.0
            }
        })
    );
    let Item::Shape(shape) = &group.items[0] else {
        panic!("{group:?}");
    };
    assert_eq!(shape.bounds.x, MAX_COORDINATE - 1.0);
    assert_eq!(shape.geometry, Geometry::Rect { radius: 1.0 });
    assert_eq!(shape.stroke.as_ref().unwrap().width, MAX_COORDINATE);
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
    // A line whose end is at 10^12 µm.
    let scene = build_page_by_id(&far_page(1000, 0, 0, &line(1)), "p", "o", &options).unwrap();
    let Item::Shape(Shape {
        geometry: Geometry::Line { to, .. },
        ..
    }) = &groups(&scene)[0].items[0]
    else {
        panic!("{scene:?}");
    };
    assert_eq!(to.x, MAX_COORDINATE);
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);

    let on_page = SceneError {
        code: SceneErrorCode::OutOfRange,
        page: Some(0),
        element: None,
        dots: None,
    };
    let on_element = SceneError {
        element: Some(0),
        ..on_page
    };
    let plain = rectangle(0, 2, 0, 0, 100);
    for (case, document, error) in [
        ("page width", far_page(MAX + 1, 0, 0, &plain), on_page),
        ("bleed", far_page(1000, MAX + 1, 0, &plain), on_page),
        ("trim radius", far_page(1000, 0, MAX + 1, &plain), on_page),
        (
            "left edge",
            far_page(1000, 0, 0, &rectangle(1001, 2, 0, 0, 100)),
            on_element,
        ),
        (
            "left edge far out",
            far_page(1000, 0, 0, &rectangle(i64::MAX, 2, 0, 0, 100)),
            on_element,
        ),
        (
            "box width",
            far_page(1000, 0, 0, &rectangle(0, MAX + 1, 0, 0, 100)),
            on_element,
        ),
        (
            "rotation centre",
            far_page(1000, 0, 0, &rectangle(999, 4, 90_000, 0, 100)),
            on_element,
        ),
        (
            "corner radius",
            far_page(1000, 0, 0, &rectangle(0, 2, 0, MAX + 1, 100)),
            on_element,
        ),
        (
            "outline width",
            far_page(1000, 0, 0, &rectangle(0, 2, 0, 0, MAX + 1)),
            on_element,
        ),
        ("line end", far_page(1000, 0, 0, &line(3)), on_element),
    ] {
        let refused = build_page_by_id(&document, "p", "o", &options).unwrap_err();
        assert_eq!(refused, error, "{case}");
    }
}
