// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-05: every shape kind drawn with solid paints, as mb-studio's
//! canvas draws it. The shape sampler, `fixtures/v6/sampler/`, builds the
//! scene that `fixtures/scene/sampler/` holds (`UPDATE_SCENES=1` writes it),
//! and each rule of the story holds on its shapes: where a line runs, a
//! rectangle's corners, where each kind's outline lies, the corners of
//! polygons and stars, and what draws nothing. `tests/scene.rs` and
//! `tests/scene_corpus.rs` hold the other fixtures, `shapes-drawn` and
//! `elements` among them.
#![cfg(all(feature = "model", feature = "v5"))]

mod scene_support;

use std::path::Path;

use mb_studio_render::model::StudioDocument;
use mb_studio_render::scene::{
    DEFAULT_MITER_LIMIT, FillRule, Geometry, Group, Item, PageScene, PathCommand, Point, Rect,
    SceneOptions, Shape, build_page, build_page_by_id,
};
use serde_json::{Value, json};

use scene_support::{Named, check_set, read_document};

const SAMPLER: &str = "fixtures/v6/sampler/shape-sampler.mbs.json";

fn sampler() -> StudioDocument {
    read_document(&Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLER))
}

fn sampler_scene() -> (StudioDocument, PageScene) {
    let document = sampler();
    let scene = build_page_by_id(&document, "shapes", "o-pdf", &SceneOptions::default())
        .expect("the sampler draws every element");
    (document, scene)
}

/// The group of the element whose id is `id`.
fn group<'s>(document: &StudioDocument, scene: &'s PageScene, id: &str) -> &'s Group {
    let elements = &document.pages[0].elements;
    scene
        .items
        .iter()
        .map(|item| match item {
            Item::Group(group) => group,
            other => panic!("not an element's group: {other:?}"),
        })
        .find(|group| {
            let element = serde_json::to_value(&elements[group.element.unwrap()]).unwrap();
            element["id"] == id
        })
        .unwrap_or_else(|| panic!("no group draws {id}"))
}

/// The one shape of the element whose id is `id`.
fn shape<'s>(document: &StudioDocument, scene: &'s PageScene, id: &str) -> &'s Shape {
    match group(document, scene, id).items.as_slice() {
        [Item::Shape(shape)] => shape,
        other => panic!("{id}: {other:?}"),
    }
}

fn at(x: f64, y: f64) -> Point {
    Point { x, y }
}

/// The ends of a line's geometry.
fn ends(shape: &Shape) -> (Point, Point) {
    match shape.geometry {
        Geometry::Line { from, to } => (from, to),
        ref other => panic!("not a line: {other:?}"),
    }
}

/// A one-page document of `elements`, each in a 12 by 12 mm box unless it
/// gives its own.
fn page_of(elements: &[Value]) -> StudioDocument {
    serde_json::from_value(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "lines",
        "title": "Lines",
        "createdAt": "2026-12-28T12:00:00Z",
        "modifiedAt": "2026-12-28T12:00:00Z",
        "pages": [{"id": "p", "size": {"width": 100000, "height": 100000}, "elements": elements}],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
    }))
    .unwrap()
}

#[test]
fn every_page_of_the_shape_sampler_builds_its_fixture_scene() {
    let named = Named {
        name: "shape-sampler".to_owned(),
        document: sampler(),
    };
    check_set("sampler", &[named]);
}

/// Every element of the sampler draws through the scene, with nothing left
/// pending, and its scene reads back from its JSON form exactly and builds
/// the same on a second run: each coordinate it computes, the corners of
/// polygons and stars and the ends of lines among them, is a whole number of
/// nanometres.
#[test]
fn the_sampler_draws_whole_and_reads_back_exactly() {
    let (document, scene) = sampler_scene();
    assert_eq!(scene.items.len(), document.pages[0].elements.len());
    let text = scene.to_json();
    assert_eq!(PageScene::from_json(&text).unwrap(), scene);
    let (_, again) = sampler_scene();
    assert_eq!(again.to_json(), text);
}

/// Acceptance: a line in a 12 by 12 mm box is drawn through its middle
/// whether it is solid and butt-capped, dashed or round-capped, as the canvas
/// draws it (decision 4 of the E4 stories, changed on 2026-12-29); its cap,
/// dash and height never move it. The next test holds it to the middle of the
/// box the projection writes.
#[test]
fn a_line_runs_through_the_middle_of_its_box_whatever_its_outline() {
    let (document, scene) = sampler_scene();
    // The sampler's 12 mm boxes: x 80, 105 and 130 mm, y 130 mm.
    assert_eq!(
        ends(shape(&document, &scene, "line-solid-tall")),
        (at(80_000.0, 136_000.0), at(92_000.0, 136_000.0))
    );
    assert_eq!(
        ends(shape(&document, &scene, "line-dashed-tall")),
        (at(105_000.0, 136_000.0), at(117_000.0, 136_000.0))
    );
    assert_eq!(
        ends(shape(&document, &scene, "line-round-tall")),
        (at(130_000.0, 136_000.0), at(142_000.0, 136_000.0))
    );
    // A box of no height, as writers write every line: through its middle,
    // whatever its outline.
    let flat = shape(&document, &scene, "line-flat");
    assert_eq!(flat.bounds.height, 2.0);
    assert_eq!(
        ends(flat),
        (at(5_000.0, 136_001.0), at(25_000.0, 136_001.0))
    );

    // Every kind of line in a 12 mm box runs through its middle, and so does
    // a line in a box 2 or 3 µm high.
    let line = |id: &str, height: u64, dash: &str, cap: &str| {
        json!({
            "id": id,
            "type": "line",
            "transform": {"x": 1000, "y": 2000, "width": 12000, "height": height},
            "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 300, "dash": dash, "cap": cap}
        })
    };
    let document = page_of(&[
        line("solid-butt", 12_000, "solid", "butt"),
        line("dashed", 12_000, "dashed", "butt"),
        line("dotted", 12_000, "dotted", "butt"),
        line("round", 12_000, "solid", "round"),
        line("square", 12_000, "solid", "square"),
        line("dashed-round", 12_000, "dashed", "round"),
        line("no-height", 2, "solid", "butt"),
        line("three", 3, "solid", "butt"),
    ]);
    let scene = build_page(
        &document,
        "p",
        &document.outputs[0],
        &SceneOptions::default(),
    )
    .unwrap();
    let middle = (at(1_000.0, 8_000.0), at(13_000.0, 8_000.0));
    let expected = [
        ("solid-butt", middle),
        ("dashed", middle),
        ("dotted", middle),
        ("round", middle),
        ("square", middle),
        ("dashed-round", middle),
        ("no-height", (at(1_000.0, 2_001.0), at(13_000.0, 2_001.0))),
        ("three", (at(1_000.0, 2_001.5), at(13_000.0, 2_001.5))),
    ];
    for (id, line) in expected {
        let shape = shape(&document, &scene, id);
        assert_eq!(ends(shape), line, "{id}");
        assert!(shape.fill.is_none(), "{id}");
        // A line's outline is its segment, open, with the document's caps.
        assert_eq!(
            shape.outline(),
            [PathCommand::MoveTo(line.0), PathCommand::LineTo(line.1)],
            "{id}"
        );
    }
}

/// Acceptance: a solid, butt-capped line lies on the middle of the box the
/// projection writes for it (`project/drawing.rs`, `line_box`), today's print
/// of a v6 line, whatever its box's height: the scene and the print draw
/// every v6 line in one place (decision 4 of the E4 stories).
#[test]
fn a_line_lies_on_the_middle_of_the_box_the_projection_writes() {
    use mb_studio_render::project::{ProjectOptions, project_page};
    use mb_studio_render::v5::document::Element as V5;

    let line = |id: &str, height: u64| {
        json!({
            "id": id,
            "type": "line",
            "transform": {"x": 2000, "y": 2000, "width": 12000, "height": height},
            "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 300}
        })
    };
    let document = page_of(&[line("tall", 12_000), line("odd", 7_001), line("flat", 2)]);
    let scene = build_page(
        &document,
        "p",
        &document.outputs[0],
        &SceneOptions::default(),
    )
    .unwrap();
    let projected = project_page(
        &document,
        "p",
        "o",
        &ProjectOptions {
            dpi: Some(203),
            thermal: true,
            store: None,
        },
    )
    .unwrap();
    let expected = [
        ("tall", (2000, 7999, 12000, 2), 8_000.0),
        ("odd", (2000, 5500, 12000, 1), 5_500.5),
        ("flat", (2000, 2000, 12000, 2), 2_001.0),
    ];
    for (id, placed, middle) in expected {
        let common = projected
            .elements
            .iter()
            .find_map(|element| match element {
                V5::Line { common, .. } if common.id == id => Some(common),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{id}: no projected line"));
        let t = &common.transform;
        assert_eq!((t.x, t.y, t.width, t.height), placed, "{id}");
        // Micrometres are far inside f64's exact integers.
        #[allow(clippy::cast_precision_loss)]
        let centre = t.y as f64 + t.height as f64 / 2.0;
        assert_eq!(centre, middle, "{id}");
        let (from, to) = ends(shape(&document, &scene, id));
        assert_eq!((from.y, to.y), (centre, centre), "{id}");
        assert_eq!((from.x, to.x), (2_000.0, 14_000.0), "{id}");
    }
}

/// A rectangle's corner radius is the document's, at most half the shorter
/// side of its box; its outline lies inside the box by half its width, with
/// its corners at most half the inset box across and down, as SVG draws the
/// canvas's `rect`.
#[test]
fn a_rectangle_keeps_its_outline_inside_its_box_and_its_radius_to_half_its_side() {
    let (document, scene) = sampler_scene();
    let radius = |id: &str| match shape(&document, &scene, id).geometry {
        Geometry::Rect { radius } => radius,
        ref other => panic!("{id}: {other:?}"),
    };
    assert_eq!(radius("rect-fill"), 0.0);
    assert_eq!(radius("rect-radius"), 3_000.0);
    // 8 mm in a box 10 mm high.
    assert_eq!(radius("rect-radius-clamped"), 5_000.0);

    // 1 mm outline: inset by 0.5 mm, from the top-left corner, clockwise.
    let stroked = shape(&document, &scene, "rect-stroke");
    assert_eq!(
        stroked.bounds,
        Rect {
            x: 30_000.0,
            y: 5_000.0,
            width: 20_000.0,
            height: 15_000.0
        }
    );
    assert_eq!(
        stroked.outline(),
        [
            PathCommand::MoveTo(at(30_500.0, 5_500.0)),
            PathCommand::LineTo(at(49_500.0, 5_500.0)),
            PathCommand::LineTo(at(49_500.0, 19_500.0)),
            PathCommand::LineTo(at(30_500.0, 19_500.0)),
            PathCommand::Close,
        ]
    );
    // A fill alone fills the box.
    let filled = shape(&document, &scene, "rect-fill").outline();
    assert_eq!(filled[0], PathCommand::MoveTo(at(5_000.0, 5_000.0)));
    assert_eq!(filled[2], PathCommand::LineTo(at(25_000.0, 20_000.0)));

    // The pill, 20 by 10 mm with 5 mm corners and a 2 mm outline: the inset
    // box is 18 by 8 mm, so its corners are 5 mm across and 4 mm down.
    let pill = shape(&document, &scene, "rect-pill-outline");
    let outline = pill.outline();
    assert_eq!(outline.len(), 10);
    let (left, top) = (pill.bounds.x + 1_000.0, pill.bounds.y + 1_000.0);
    assert_eq!(outline[0], PathCommand::MoveTo(at(left + 5_000.0, top)));
    assert_eq!(outline[1], PathCommand::LineTo(at(left + 13_000.0, top)));
    let PathCommand::CubicTo(_, _, end) = outline[2] else {
        panic!("{outline:?}");
    };
    assert_eq!(end, at(left + 18_000.0, top + 4_000.0));
    // The last corner ends where the path began.
    let PathCommand::CubicTo(_, _, end) = outline[8] else {
        panic!("{outline:?}");
    };
    assert_eq!(end, at(left + 5_000.0, top));
    assert_eq!(outline[9], PathCommand::Close);
    assert_eq!(pill.fill_rule(), FillRule::Nonzero);
}

/// An ellipse is inscribed in its box inset by half its outline, from its
/// rightmost point, clockwise.
#[test]
fn an_ellipse_keeps_its_outline_inside_its_box() {
    let (document, scene) = sampler_scene();
    // 20 by 15 mm at 30, 30 mm, with a 1 mm outline: radii 9.5 and 7 mm.
    let outline = shape(&document, &scene, "ellipse-stroke").outline();
    assert_eq!(outline.len(), 6);
    let (cx, cy) = (40_000.0, 37_500.0);
    assert_eq!(outline[0], PathCommand::MoveTo(at(cx + 9_500.0, cy)));
    let ends: Vec<Point> = outline[1..5]
        .iter()
        .map(|command| match command {
            PathCommand::CubicTo(_, _, end) => *end,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        ends,
        [
            at(cx, cy + 7_000.0),
            at(cx - 9_500.0, cy),
            at(cx, cy - 7_000.0),
            at(cx + 9_500.0, cy)
        ]
    );
    // A fill alone is the ellipse inscribed in the box itself.
    let filled = shape(&document, &scene, "ellipse-fill").outline();
    assert_eq!(filled[0], PathCommand::MoveTo(at(25_000.0, 37_500.0)));
}

/// A triangle's outline is centred on its edges, its apex at the top centre
/// of its box; a polygon's and a star's corners are the canvas's, centred
/// on their edges too; and every outline of the sampler has the miter limit
/// the canvas strokes with, [`DEFAULT_MITER_LIMIT`], SVG's 4, as its
/// `Stroke::miter_limit`.
#[test]
fn triangles_polygons_and_stars_are_stroked_on_their_edges() {
    assert_eq!(DEFAULT_MITER_LIMIT, 4.0);
    let (document, scene) = sampler_scene();
    let strokes: Vec<f64> = scene
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Group(group) => Some(&group.items),
            _ => None,
        })
        .flatten()
        .filter_map(|item| match item {
            Item::Shape(shape) => shape.stroke.as_ref().map(|stroke| stroke.miter_limit),
            _ => None,
        })
        .collect();
    assert!(strokes.len() > 30, "{}", strokes.len());
    assert!(strokes.iter().all(|limit| *limit == DEFAULT_MITER_LIMIT));
    let triangle = shape(&document, &scene, "triangle-mitre");
    assert_eq!(
        triangle.outline(),
        [
            PathCommand::MoveTo(at(15_000.0, 55_000.0)),
            PathCommand::LineTo(at(25_000.0, 70_000.0)),
            PathCommand::LineTo(at(5_000.0, 70_000.0)),
            PathCommand::Close,
        ]
    );

    // The hexagon, 20 mm at 5, 80 mm: its first corner at the top centre,
    // the next clockwise, on the circle inscribed in the box.
    let hexagon = shape(&document, &scene, "polygon-hexagon");
    let Geometry::Polygon { points } = &hexagon.geometry else {
        panic!("{hexagon:?}");
    };
    assert_eq!(points.len(), 6);
    assert_eq!(points[0], at(15_000.0, 80_000.0));
    assert_eq!(points[1], at(23_660.254, 85_000.0));
    assert_eq!(points[3], at(15_000.0, 100_000.0));
    assert_eq!(
        hexagon.outline(),
        std::iter::once(PathCommand::MoveTo(points[0]))
            .chain(points[1..].iter().map(|point| PathCommand::LineTo(*point)))
            .chain(std::iter::once(PathCommand::Close))
            .collect::<Vec<_>>()
    );
    // 40 sides are drawn as 24, as the canvas draws them.
    let Geometry::Polygon { points } = &shape(&document, &scene, "polygon-sides-past-24").geometry
    else {
        panic!("not a polygon");
    };
    assert_eq!(points.len(), 24);
    // A star's every other corner is on its inner radius, half the outer
    // one by default.
    let Geometry::Polygon { points } = &shape(&document, &scene, "star-five").geometry else {
        panic!("not a polygon");
    };
    assert_eq!(points.len(), 10);
    let centre = at(15_000.0, 115_000.0);
    let radius = |point: &Point| (point.x - centre.x).hypot(point.y - centre.y);
    assert!((radius(&points[0]) - 10_000.0).abs() < 0.001);
    assert!((radius(&points[1]) - 5_000.0).abs() < 0.001);
    // Rounded corners are quadratic curves through each corner, closed.
    for id in ["polygon-rounded", "star-rounded"] {
        let Geometry::Path {
            commands,
            fill_rule: FillRule::Nonzero,
        } = &shape(&document, &scene, id).geometry
        else {
            panic!("{id}: not a path");
        };
        let corners = if id == "star-rounded" { 12 } else { 5 };
        assert_eq!(commands.len(), 2 + 2 * corners, "{id}");
        assert!(matches!(commands[0], PathCommand::MoveTo(_)), "{id}");
        assert!(matches!(commands[1], PathCommand::QuadTo(..)), "{id}");
        assert_eq!(commands.last(), Some(&PathCommand::Close), "{id}");
    }
}

/// The corners of the sampler's varied polygon and star, and of its rounded
/// pentagon, as mb-studio's `shapeVertices` and `shapePathData`
/// (`core/geometry/shape-geometry.ts` at mb-studio `88fdb48`) compute them in
/// Node, in micrometres: the scene draws the corners the canvas draws, to a
/// nanometre.
#[test]
fn polygon_and_star_corners_are_the_canvas_corners() {
    let (document, scene) = sampler_scene();
    let corners = |id: &str| -> Vec<Point> {
        match &shape(&document, &scene, id).geometry {
            Geometry::Polygon { points } => points.clone(),
            Geometry::Path { commands, .. } => commands
                .iter()
                .flat_map(|command| match command {
                    PathCommand::MoveTo(point) | PathCommand::LineTo(point) => vec![*point],
                    PathCommand::QuadTo(control, point) => vec![*control, *point],
                    PathCommand::Close => Vec::new(),
                    other => panic!("{other:?}"),
                })
                .collect(),
            other => panic!("{id}: {other:?}"),
        }
    };
    for (id, expected) in canvas_corners() {
        let points = corners(id);
        assert_eq!(points.len(), expected.len(), "{id}");
        for (index, (point, (x, y))) in points.iter().zip(expected).enumerate() {
            assert!(
                (point.x - x).abs() <= 0.001 && (point.y - y).abs() <= 0.001,
                "{id} corner {index}: {point:?}, the canvas {x}, {y}"
            );
        }
    }
}

/// An outline 0 wide draws nothing and is left out; a shape with neither a
/// fill nor an outline draws nothing, so its element's group is empty; and a
/// rectangle whose outline is wider than its box has no outline path, as the
/// canvas draws no `rect` whose inset box has no width.
#[test]
fn what_draws_nothing_is_left_out() {
    let (document, scene) = sampler_scene();
    let zero = shape(&document, &scene, "rect-zero-outline");
    assert!(zero.fill.is_some() && zero.stroke.is_none());
    assert_eq!(
        zero.outline()[0],
        PathCommand::MoveTo(at(155_000.0, 5_000.0))
    );
    assert!(group(&document, &scene, "line-zero-width").items.is_empty());
    assert!(group(&document, &scene, "nothing").items.is_empty());
    let past = shape(&document, &scene, "rect-outline-past-box");
    assert_eq!(past.stroke.as_ref().unwrap().width, 4_000.0);
    assert!(past.outline().is_empty());
}

/// A rectangle or an ellipse whose outline is exactly as wide as its box, a
/// 3 mm outline in a 3 mm box, or as wide as its box is high, keeps its fill
/// and its outline in the scene but has no outline path, so a backend draws
/// nothing for it: its inset box has no width or no height, and the canvas
/// draws no SVG `rect` or `ellipse` of no size, its solid fill included. A
/// micrometre narrower, the outline path is the 1 µm box in the middle.
/// (v5's own rectangle fills such a box with the outline's colour, which the
/// dots backend keeps, story E4-17; the canvas still paints a gradient or a
/// pattern fill there as a CSS background, which story E4-06 decides.)
#[test]
fn an_outline_as_wide_as_its_box_leaves_nothing_to_draw() {
    let shape_of = |id: &str, kind: &str, width: u64, height: u64, outline: u64| {
        json!({
            "id": id,
            "type": kind,
            "transform": {"x": 1000, "y": 1000, "width": width, "height": height},
            "fill": {"type": "solid", "color": "#FF0000"},
            "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": outline}
        })
    };
    let document = page_of(&[
        shape_of("square", "rectangle", 3_000, 3_000, 3_000),
        shape_of("circle", "ellipse", 3_000, 3_000, 3_000),
        shape_of("wide", "rectangle", 10_000, 3_000, 3_000),
        shape_of("narrower", "rectangle", 3_000, 3_000, 2_999),
    ]);
    let scene = build_page(
        &document,
        "p",
        &document.outputs[0],
        &SceneOptions::default(),
    )
    .unwrap();
    for id in ["square", "circle", "wide"] {
        let shape = shape(&document, &scene, id);
        assert!(shape.fill.is_some(), "{id}");
        assert_eq!(
            shape.stroke.as_ref().map(|stroke| stroke.width),
            Some(3_000.0),
            "{id}"
        );
        assert!(shape.outline().is_empty(), "{id}");
    }
    assert_eq!(
        shape(&document, &scene, "narrower").outline(),
        [
            PathCommand::MoveTo(at(2_499.5, 2_499.5)),
            PathCommand::LineTo(at(2_500.5, 2_499.5)),
            PathCommand::LineTo(at(2_500.5, 2_500.5)),
            PathCommand::LineTo(at(2_499.5, 2_500.5)),
            PathCommand::Close,
        ]
    );
}

/// A path's outline is its commands, and it fills with its own rule; every
/// other kind fills nonzero.
#[test]
fn a_path_is_filled_with_its_own_rule() {
    let (document, scene) = sampler_scene();
    let holed = shape(&document, &scene, "path-evenodd");
    let Geometry::Path {
        commands,
        fill_rule,
    } = &holed.geometry
    else {
        panic!("{holed:?}");
    };
    assert_eq!(*fill_rule, FillRule::Evenodd);
    assert_eq!(holed.fill_rule(), FillRule::Evenodd);
    assert_eq!(&holed.outline(), commands);
    assert_eq!(
        shape(&document, &scene, "triangle-mitre").fill_rule(),
        FillRule::Nonzero
    );
}

/// The corners mb-studio's canvas computes for the sampler's polygons and
/// stars: `shapeVertices` (or for a rounded one the points of
/// `shapePathData`, a control point and an end per corner after the start),
/// scaled to the element's box and placed at its left and top, in
/// micrometres to three decimals, as Node 22 computes them.
fn canvas_corners() -> Vec<(&'static str, Vec<(f64, f64)>)> {
    vec![
        (
            "polygon-random",
            vec![
                (65000.0, 81044.877),
                (74111.443, 82733.867),
                (75187.964, 92325.336),
                (70079.879, 100548.477),
                (61443.297, 97385.57),
                (53863.268, 92541.886),
                (57616.43, 84111.799),
            ],
        ),
        (
            "polygon-rounded",
            vec![
                (33342.604, 87836.881),
                (40000.0, 80000.0),
                (46657.396, 87836.881),
                (40000.0, 83000.0),
                (49510.565, 86909.83),
                (44114.497, 95663.119),
                (46657.396, 87836.881),
                (45877.853, 98090.17),
                (35885.503, 95663.119),
                (44114.497, 95663.119),
                (34122.147, 98090.17),
                (33342.604, 87836.881),
                (35885.503, 95663.119),
                (30489.435, 86909.83),
                (40000.0, 83000.0),
                (33342.604, 87836.881),
            ],
        ),
        (
            "star-random",
            vec![
                (115000.0, 106485.929),
                (116633.301, 111608.415),
                (123180.84, 108475.998),
                (119063.171, 114072.608),
                (124021.945, 117059.2),
                (117796.605, 117230.218),
                (119201.595, 123724.701),
                (115000.0, 118855.38),
                (109688.012, 126030.456),
                (109930.681, 119042.647),
                (103184.638, 117696.779),
                (110126.306, 113887.611),
                (106515.56, 108233.885),
                (112360.091, 109518.173),
            ],
        ),
        (
            "star-rounded",
            vec![
                (61000.0, 108071.797),
                (65000.0, 105000.0),
                (69000.0, 108071.797),
                (65000.0, 111000.0),
                (67500.0, 110669.873),
                (68464.102, 113000.0),
                (69000.0, 108071.797),
                (73660.254, 110000.0),
                (73000.0, 115000.0),
                (68464.102, 113000.0),
                (70000.0, 115000.0),
                (68464.102, 117000.0),
                (73000.0, 115000.0),
                (73660.254, 120000.0),
                (69000.0, 121928.203),
                (68464.102, 117000.0),
                (67500.0, 119330.127),
                (65000.0, 119000.0),
                (69000.0, 121928.203),
                (65000.0, 125000.0),
                (61000.0, 121928.203),
                (65000.0, 119000.0),
                (62500.0, 119330.127),
                (61535.898, 117000.0),
                (61000.0, 121928.203),
                (56339.746, 120000.0),
                (57000.0, 115000.0),
                (61535.898, 117000.0),
                (60000.0, 115000.0),
                (61535.898, 113000.0),
                (57000.0, 115000.0),
                (56339.746, 110000.0),
                (61000.0, 108071.797),
                (61535.898, 113000.0),
                (62500.0, 110669.873),
                (65000.0, 111000.0),
                (61000.0, 108071.797),
            ],
        ),
        (
            "star-sharp",
            vec![
                (90000.0, 105000.0),
                (90587.785, 114190.983),
                (99510.565, 111909.83),
                (90951.057, 115309.017),
                (95877.853, 123090.17),
                (90000.0, 116000.0),
                (84122.147, 123090.17),
                (89048.943, 115309.017),
                (80489.435, 111909.83),
                (89412.215, 114190.983),
            ],
        ),
    ]
}
