// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-06: gradients, patterns and dashes, laid out on the page as
//! mb-studio's canvas lays them out. The shape sampler's second page,
//! `paints` (`fixtures/v6/sampler/shape-sampler.mbs.json`), builds the scene
//! that `fixtures/scene/sampler/` holds (`tests/scene_shapes.rs` compares the
//! whole file), and each rule of the story holds on its shapes.
//!
//! The canvas's rules are written out a second time here, from CSS and SVG
//! rather than from the scene's types: where a CSS gradient's ends lie, an
//! SVG gradient's offset in the unit square, and which points of a CSS
//! pattern background are its foreground. Each paint of the sampler is held
//! to them at points across its box, away from the edges of its stripes,
//! dots and lines, so the scene draws what the canvas draws.
#![cfg(all(feature = "model", feature = "v5"))]

mod scene_support;

use std::f64::consts::SQRT_2;
use std::path::Path;

use mb_studio_render::model::StudioDocument;
use mb_studio_render::scene::{
    Cap, Geometry, Group, Item, Join, PageScene, Paint, PathCommand, Pattern, Point, Rect,
    SceneOptions, Shape, Spread, Stroke, Tile, Transform, build_page, build_page_by_id,
};
use serde_json::{Value, json};

use scene_support::read_document;

const SAMPLER: &str = "fixtures/v6/sampler/shape-sampler.mbs.json";

/// A CSS pixel, 1/96 inch, in micrometres.
const CSS_PIXEL: f64 = 25_400.0 / 96.0;

fn sampler() -> StudioDocument {
    read_document(&Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLER))
}

fn paints_scene() -> (StudioDocument, PageScene) {
    let document = sampler();
    let scene = build_page_by_id(&document, "paints", "o-pdf", &SceneOptions::default())
        .expect("the sampler draws every element");
    (document, scene)
}

/// The page `paints`, its elements as JSON.
fn paints_page(document: &StudioDocument) -> Vec<Value> {
    let page = document
        .pages
        .iter()
        .find(|page| page.id.as_str() == "paints")
        .unwrap();
    page.elements
        .iter()
        .map(|element| serde_json::to_value(element).unwrap())
        .collect()
}

/// The group of the element whose id is `id`.
fn group<'s>(document: &StudioDocument, scene: &'s PageScene, id: &str) -> &'s Group {
    let elements = paints_page(document);
    scene
        .items
        .iter()
        .map(|item| match item {
            Item::Group(group) => group,
            other => panic!("not an element's group: {other:?}"),
        })
        .find(|group| elements[group.element.unwrap()]["id"] == id)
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

/// The element's box as the document writes it.
fn element_box(document: &StudioDocument, id: &str) -> Rect {
    let elements = paints_page(document);
    let element = elements.iter().find(|element| element["id"] == id).unwrap();
    let number = |key: &str| element["transform"][key].as_f64().unwrap();
    Rect {
        x: number("x"),
        y: number("y"),
        width: number("width"),
        height: number("height"),
    }
}

/// Points across `rect`, `n` by `n`, at the centres of its cells.
fn samples(rect: Rect, n: u32) -> Vec<Point> {
    let mut points = Vec::new();
    for row in 0..n {
        for column in 0..n {
            points.push(at(
                rect.x + rect.width * (f64::from(column) + 0.5) / f64::from(n),
                rect.y + rect.height * (f64::from(row) + 0.5) / f64::from(n),
            ));
        }
    }
    points
}

/// A [`Paint::Axial`]'s offset at `p`, as a fraction: 0 on the line through
/// `start` square to the axis, 1 on the one through `end`.
fn axial_offset(paint: &Paint, p: Point) -> f64 {
    let Paint::Axial { start, end, .. } = paint else {
        panic!("not a linear gradient: {paint:?}");
    };
    let axis = (end.x - start.x, end.y - start.y);
    ((p.x - start.x) * axis.0 + (p.y - start.y) * axis.1) / (axis.0 * axis.0 + axis.1 * axis.1)
}

/// A [`Paint::Elliptical`]'s offset at `p` when its focus is its centre:
/// how far out from the centre `p` lies, 1 on the outer ellipse.
fn elliptical_offset(paint: &Paint, p: Point) -> f64 {
    let Paint::Elliptical {
        centre,
        radius_x,
        radius_y,
        focus,
        ..
    } = paint
    else {
        panic!("not a radial gradient: {paint:?}");
    };
    assert_eq!(focus, centre);
    let (dx, dy) = (p.x - centre.x, p.y - centre.y);
    let determinant = radius_x.x * radius_y.y - radius_y.x * radius_x.y;
    let u = (radius_y.y * dx - radius_y.x * dy) / determinant;
    let v = (-radius_x.y * dx + radius_x.x * dy) / determinant;
    u.hypot(v)
}

/// CSS's `linear-gradient(<angle>deg)` in `rect` (CSS Images 3, "linear
/// gradient syntax"): the gradient line points up at 0 and turns
/// clockwise; its start is where the perpendicular through the corner of the
/// box it points away from crosses it, and its end where the one through the
/// opposite corner does. Returns those two corners.
fn css_corners(rect: Rect, degrees: f64) -> (Point, Point) {
    let (left, top) = (rect.x, rect.y);
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    match degrees.rem_euclid(360.0) {
        d if d < 90.0 => (at(left, bottom), at(right, top)),
        d if d < 180.0 => (at(left, top), at(right, bottom)),
        d if d < 270.0 => (at(right, top), at(left, bottom)),
        _ => (at(right, bottom), at(left, top)),
    }
}

/// Holds a shape's linear gradient to CSS's: offset 0 through the start
/// corner, 1 through the end corner, and the axis pointing along the angle.
fn assert_css_linear(paint: &Paint, rect: Rect, degrees: f64, id: &str) {
    let (from, to) = css_corners(rect, degrees);
    assert!(axial_offset(paint, from).abs() < 1e-6, "{id}: start corner");
    assert!(
        (axial_offset(paint, to) - 1.0).abs() < 1e-6,
        "{id}: end corner"
    );
    let Paint::Axial { start, end, .. } = paint else {
        unreachable!();
    };
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let radians = degrees.to_radians();
    // Along (sin, -cos): the cross product with it is 0, the dot product
    // positive.
    let length = dx.hypot(dy);
    assert!(
        (dx * -radians.cos() - dy * radians.sin()).abs() / length < 1e-6,
        "{id}: direction"
    );
    assert!(dx * radians.sin() - dy * radians.cos() > 0.0, "{id}: sense");
}

/// SVG's offset of an `objectBoundingBox` `linearGradient` from (0, 0) to
/// (1, 0) with `gradientTransform="rotate(<angle> .5 .5)"`, at `p`: `p` in
/// the unit square of `rect`, turned back about the square's centre, its x.
fn svg_linear_offset(rect: Rect, degrees: f64, p: Point) -> f64 {
    let (u, v) = (
        (p.x - rect.x) / rect.width - 0.5,
        (p.y - rect.y) / rect.height - 0.5,
    );
    let (sin, cos) = degrees.to_radians().sin_cos();
    // The inverse of a clockwise turn (y down) by the angle.
    u * cos + v * sin + 0.5
}

/// Whether the canvas's CSS background of a pattern (`element-style.ts`,
/// `fillPaint`) shows its foreground at `p` in `rect`, for a tile of side
/// `s` micrometres: `None` within `margin` of an edge of its marks, where a
/// renderer's pixels may go either way.
fn css_pattern_foreground(
    pattern: Pattern,
    s: f64,
    rect: Rect,
    p: Point,
    margin: f64,
) -> Option<bool> {
    // Whether `x` lies in [low, high) of a period, clear of its edges.
    let within = |x: f64, low: f64, high: f64| -> Option<bool> {
        let near = |edge: f64| (x - edge).abs() < margin;
        if near(low) || near(high) {
            return None;
        }
        Some(x > low && x < high)
    };
    match pattern {
        // `radial-gradient(circle, fg 0 max(1px, 0.12s), transparent
        // max(1px, 0.13s)) 0 0 / s s`: a dot at the centre of each tile from
        // the top-left corner, blurred from its first radius to its second.
        Pattern::Dots => {
            let u = (p.x - rect.x).rem_euclid(s) - s / 2.0;
            let v = (p.y - rect.y).rem_euclid(s) - s / 2.0;
            let distance = u.hypot(v);
            let (inner, outer) = (CSS_PIXEL.max(0.12 * s), CSS_PIXEL.max(0.13 * s));
            if distance < inner - margin {
                Some(true)
            } else if distance > outer + margin {
                Some(false)
            } else {
                None
            }
        }
        // `repeating-linear-gradient(45deg, bg 0 0.4s, fg 0.4s 0.6s)`: the
        // gradient line starts where the perpendicular through the bottom-left
        // corner crosses it, and points up and right.
        Pattern::Diagonal => {
            let along = ((p.x - rect.x) + (rect.y + rect.height - p.y)) / SQRT_2;
            let phase = along.rem_euclid(0.6 * s);
            match (phase < margin) || (0.6 * s - phase < margin) {
                true => None,
                false => within(phase, 0.4 * s, 0.6 * s),
            }
        }
        // `repeating-linear-gradient(0deg, transparent 0 0.9s, fg 0.9s s)`
        // up from the bottom edge, over `repeating-linear-gradient(90deg,
        // bg 0 0.9s, fg 0.9s s)` right from the left edge.
        Pattern::Grid => {
            let up = (rect.y + rect.height - p.y).rem_euclid(s);
            let right = (p.x - rect.x).rem_euclid(s);
            let horizontal = match (up < margin) || (s - up < margin) {
                true => None,
                false => within(up, 0.9 * s, s),
            };
            let vertical = match (right < margin) || (s - right < margin) {
                true => None,
                false => within(right, 0.9 * s, s),
            };
            match (horizontal, vertical) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            }
        }
    }
}

/// The points of a path, its curves cut into 64 straight pieces each, as
/// closed rings.
fn rings(commands: &[PathCommand]) -> Vec<Vec<Point>> {
    let mut rings: Vec<Vec<Point>> = Vec::new();
    let mut current = at(0.0, 0.0);
    for command in commands {
        match *command {
            PathCommand::MoveTo(to) => {
                rings.push(vec![to]);
                current = to;
            }
            PathCommand::LineTo(to) => {
                rings.last_mut().unwrap().push(to);
                current = to;
            }
            PathCommand::QuadTo(control, to) => {
                for step in 1..=64 {
                    let t = f64::from(step) / 64.0;
                    let u = 1.0 - t;
                    rings.last_mut().unwrap().push(at(
                        u * u * current.x + 2.0 * u * t * control.x + t * t * to.x,
                        u * u * current.y + 2.0 * u * t * control.y + t * t * to.y,
                    ));
                }
                current = to;
            }
            PathCommand::CubicTo(a, b, to) => {
                for step in 1..=64 {
                    let t = f64::from(step) / 64.0;
                    let u = 1.0 - t;
                    let (k0, k1, k2, k3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    rings.last_mut().unwrap().push(at(
                        k0 * current.x + k1 * a.x + k2 * b.x + k3 * to.x,
                        k0 * current.y + k1 * a.y + k2 * b.y + k3 * to.y,
                    ));
                }
                current = to;
            }
            PathCommand::Close => {}
        }
    }
    rings
}

/// Whether `p` is inside the rings, by the nonzero rule.
fn inside(rings: &[Vec<Point>], p: Point) -> bool {
    let mut winding = 0;
    for ring in rings {
        for (index, a) in ring.iter().enumerate() {
            let b = ring[(index + 1) % ring.len()];
            if a.y <= p.y
                && b.y > p.y
                && (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y) > 0.0
            {
                winding += 1;
            } else if a.y > p.y
                && b.y <= p.y
                && (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y) < 0.0
            {
                winding -= 1;
            }
        }
    }
    winding != 0
}

/// Whether a pattern's tile puts its foreground at `p`: `p` taken into the
/// tile it falls in, which shows its own marks only.
fn tile_foreground(tile: &Tile, p: Point) -> bool {
    let local = at(
        (p.x - tile.origin.x).rem_euclid(tile.size),
        (p.y - tile.origin.y).rem_euclid(tile.size),
    );
    inside(&rings(&tile.marks), local)
}

#[test]
fn the_paints_page_draws_whole_and_reads_back_exactly() {
    let (document, scene) = paints_scene();
    let elements = paints_page(&document);
    assert_eq!(elements.len(), 64);
    assert_eq!(scene.items.len(), elements.len());
    for item in &scene.items {
        let Item::Group(group) = item else {
            panic!("{item:?}");
        };
        assert!(
            !group.items.is_empty(),
            "{}",
            elements[group.element.unwrap()]["id"]
        );
    }
    let text = scene.to_json();
    assert_eq!(PageScene::from_json(&text).unwrap(), scene);
    let (_, again) = paints_scene();
    assert_eq!(again.to_json(), text);
}

/// Every shape but a path lays its linear gradient out as the canvas's CSS
/// `linear-gradient` of its box, its stops' alphas kept, the gradient turning
/// with the box: it lies in the box's own coordinates, under the group's
/// rotation.
#[test]
fn a_shape_s_linear_gradient_is_the_canvas_s_css_gradient_of_its_box() {
    let (document, scene) = paints_scene();
    for (id, degrees) in [
        ("linear-up", 0.0),
        ("linear-right", 90.0),
        ("linear-45-wide", 45.0),
        ("linear-210-three-stops", 210.0),
        ("linear-hard-stop", 90.0),
        ("linear-transparent", 0.0),
        ("linear-rotated", 90.0),
        ("linear-rounded-outline", 90.0),
        ("linear-triangle", 90.0),
        ("linear-star", 45.0),
        ("linear-ellipse", 135.0),
        ("dashed-gradient-fill", 90.0),
    ] {
        let shape = shape(&document, &scene, id);
        let rect = element_box(&document, id);
        assert_eq!(shape.bounds, rect, "{id}");
        let fill = shape.fill.as_ref().unwrap();
        assert_css_linear(fill, rect, degrees, id);
        assert!(
            matches!(
                fill,
                Paint::Axial {
                    spread: Spread::Pad,
                    ..
                }
            ),
            "{id}"
        );
    }
    // At 0, from the middle of the bottom edge to the middle of the top one.
    let up = shape(&document, &scene, "linear-up");
    let Some(Paint::Axial {
        start, end, stops, ..
    }) = &up.fill
    else {
        panic!();
    };
    assert_eq!(
        (*start, *end),
        (at(15_000.0, 20_000.0), at(15_000.0, 5_000.0))
    );
    assert_eq!(stops.len(), 2);
    // A stop's alpha stays.
    let transparent = shape(&document, &scene, "linear-transparent");
    let Some(Paint::Axial { stops, .. }) = &transparent.fill else {
        panic!();
    };
    assert_eq!(stops[1].colour.rgba, [0x2e, 0x5e, 0x4e, 0]);
    // The hard stop keeps both stops at 500.
    let hard = shape(&document, &scene, "linear-hard-stop");
    let Some(Paint::Axial { stops, .. }) = &hard.fill else {
        panic!();
    };
    let offsets: Vec<u16> = stops.iter().map(|stop| stop.offset).collect();
    assert_eq!(offsets, [0, 500, 500, 1000]);
    // Turned with its box: the group turns it, and the paint lies in the
    // box's own coordinates, left to right.
    let turned = group(&document, &scene, "linear-rotated");
    assert!(matches!(
        turned.transform,
        Some(Transform::Rotate {
            millidegrees: 30_000,
            ..
        })
    ));
}

/// A radial gradient of every shape but a path is CSS's
/// `radial-gradient(circle)` of its box: from its centre to its farthest
/// corner.
#[test]
fn a_shape_s_radial_gradient_is_a_circle_to_its_farthest_corner() {
    let (document, scene) = paints_scene();
    for id in [
        "radial-rectangle",
        "radial-ellipse",
        "radial-transparent",
        "radial-polygon",
        "radial-wide",
    ] {
        let shape = shape(&document, &scene, id);
        let rect = element_box(&document, id);
        let fill = shape.fill.as_ref().unwrap();
        let radius = rect.width.hypot(rect.height) / 2.0;
        for p in samples(rect, 9) {
            let css = (p.x - rect.centre().x).hypot(p.y - rect.centre().y) / radius;
            assert!((elliptical_offset(fill, p) - css).abs() < 1e-6, "{id}");
        }
        // Each corner on the outer circle.
        assert!(
            (elliptical_offset(fill, at(rect.x, rect.y)) - 1.0).abs() < 1e-6,
            "{id}"
        );
    }
    let wide = shape(&document, &scene, "radial-rectangle");
    assert_eq!(
        wide.fill,
        Some(Paint::Elliptical {
            centre: at(15_000.0, 37_500.0),
            radius_x: at(12_500.0, 0.0),
            radius_y: at(0.0, 12_500.0),
            focus: at(15_000.0, 37_500.0),
            stops: match &wide.fill {
                Some(Paint::Elliptical { stops, .. }) => stops.clone(),
                _ => unreachable!(),
            },
            spread: Spread::Pad,
        })
    );
}

/// A path lays its gradient out as the canvas's SVG does: an
/// `objectBoundingBox` gradient in the unit square of the box its geometry
/// spans, turned in that square, and a radial one the ellipse inscribed in
/// it. A path that spans only the middle of its box, or a curve whose control
/// points lie past it, has its gradient over what it spans.
#[test]
fn a_path_s_gradient_turns_in_the_unit_square_of_what_it_spans() {
    let (document, scene) = paints_scene();
    let spans = |id: &str, x0: f64, y0: f64, x1: f64, y1: f64| {
        let rect = element_box(&document, id);
        Rect {
            x: rect.x + x0 * rect.width,
            y: rect.y + y0 * rect.height,
            width: (x1 - x0) * rect.width,
            height: (y1 - y0) * rect.height,
        }
    };
    for (id, span, degrees) in [
        (
            "path-linear-0",
            spans("path-linear-0", 0.0, 0.0, 1.0, 1.0),
            0.0,
        ),
        (
            "path-linear-45-wide",
            spans("path-linear-45-wide", 0.0, 0.0, 1.0, 1.0),
            45.0,
        ),
        (
            "path-linear-90",
            spans("path-linear-90", 0.0, 0.0, 1.0, 1.0),
            90.0,
        ),
        (
            "path-inset",
            spans("path-inset", 0.25, 0.25, 0.75, 0.75),
            0.0,
        ),
        // The curve from (0, 0.5) through (0, 0) and (1, 0) to (1, 0.5) and
        // back below turns at 0.125 and 0.875 of the box's height.
        (
            "path-curve",
            spans("path-curve", 0.0, 0.125, 1.0, 0.875),
            90.0,
        ),
    ] {
        let fill = shape(&document, &scene, id).fill.as_ref().unwrap();
        for p in samples(span, 7) {
            let svg = svg_linear_offset(span, degrees, p);
            assert!((axial_offset(fill, p) - svg).abs() < 1e-6, "{id}");
        }
    }
    // At 0 the gradient runs from the left edge of what the path spans to
    // its right edge, not its box's.
    let inset = shape(&document, &scene, "path-inset");
    let rect = element_box(&document, "path-inset");
    let Some(Paint::Axial { start, end, .. }) = &inset.fill else {
        panic!();
    };
    assert_eq!(
        (*start, *end),
        (
            at(rect.x + 5_000.0, rect.y + 3_750.0),
            at(rect.x + 15_000.0, rect.y + 3_750.0)
        )
    );
    // At 45 in a wide box the gradient is turned in the square: its offset
    // is 0.5 along the box's other diagonal, which on the page is not square
    // to a line at 45 degrees.
    let wide = shape(&document, &scene, "path-linear-45-wide");
    let rect = element_box(&document, "path-linear-45-wide");
    let fill = wide.fill.as_ref().unwrap();
    for corner in [
        at(rect.x, rect.y + rect.height),
        at(rect.x + rect.width, rect.y),
    ] {
        assert!((axial_offset(fill, corner) - 0.5).abs() < 1e-6);
    }
    // A radial gradient is the ellipse inscribed in the box it spans.
    let radial = shape(&document, &scene, "path-radial");
    let rect = element_box(&document, "path-radial");
    let fill = radial.fill.as_ref().unwrap();
    for p in samples(rect, 9) {
        let (u, v) = (
            (p.x - rect.centre().x) / (rect.width / 2.0),
            (p.y - rect.centre().y) / (rect.height / 2.0),
        );
        assert!((elliptical_offset(fill, p) - u.hypot(v)).abs() < 1e-6);
    }
}

/// Acceptance: a gradient outline is drawn as a gradient, where the canvas
/// shows E3-11's limit, its first stop's colour, and the projection refuses
/// it. An outline's paint is laid out as its shape's fill would be, and a
/// pattern outline is a pattern.
#[test]
fn a_gradient_outline_is_drawn_as_a_gradient() {
    use mb_studio_render::project::{ProjectErrorCode, ProjectOptions, project_page};

    let (document, scene) = paints_scene();
    let stroke = |id: &str| -> Stroke { shape(&document, &scene, id).stroke.clone().unwrap() };
    for (id, degrees) in [
        ("outline-linear-rectangle", 90.0),
        ("outline-linear-triangle", 0.0),
        ("outline-linear-star", 90.0),
        ("outline-linear-line", 90.0),
        ("outline-linear-dashed", 90.0),
        ("outline-transparent", 90.0),
    ] {
        assert_css_linear(&stroke(id).paint, element_box(&document, id), degrees, id);
    }
    // A line's gradient at 90 runs along it, from its start to its end.
    let line = shape(&document, &scene, "outline-linear-line");
    let Geometry::Line { from, to } = line.geometry else {
        panic!();
    };
    let paint = &line.stroke.as_ref().unwrap().paint;
    assert!(axial_offset(paint, from).abs() < 1e-9);
    assert!((axial_offset(paint, to) - 1.0).abs() < 1e-9);
    assert!(matches!(
        stroke("outline-radial-ellipse").paint,
        Paint::Elliptical { .. }
    ));
    assert!(matches!(
        stroke("path-gradient-outline").paint,
        Paint::Axial { .. }
    ));
    assert!(matches!(
        stroke("outline-pattern").paint,
        Paint::Pattern {
            pattern: Pattern::Grid,
            ..
        }
    ));
    // The dashed one keeps its dashes.
    assert_eq!(stroke("outline-linear-dashed").dash, [3_000.0, 2_000.0]);

    // The projection refuses the same outline.
    let document: StudioDocument = serde_json::from_value(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "outline",
        "title": "Outline",
        "createdAt": "2026-12-29T12:00:00Z",
        "modifiedAt": "2026-12-29T12:00:00Z",
        "pages": [{"id": "p", "size": {"width": 30000, "height": 20000}, "elements": [{
            "id": "r",
            "type": "rectangle",
            "transform": {"x": 5000, "y": 2500, "width": 20000, "height": 15000},
            "stroke": {
                "paint": {"type": "linear", "angle": 90000, "stops": [
                    {"offset": 0, "color": "#2E5E4E"},
                    {"offset": 1000, "color": "#B87333"}
                ]},
                "width": 2000
            }
        }]}],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "o", "name": "O", "kind": "thermal", "dpi": 203, "colour": {"space": "mono"}}]
    }))
    .unwrap();
    let refused = project_page(&document, "p", "o", &ProjectOptions::default()).unwrap_err();
    assert_eq!(refused.code, ProjectErrorCode::Unsupported);
    let scene = build_page(
        &document,
        "p",
        &document.outputs[0],
        &SceneOptions::default(),
    )
    .unwrap();
    let Some(Item::Group(group)) = scene.items.first() else {
        panic!();
    };
    let [Item::Shape(shape)] = group.items.as_slice() else {
        panic!();
    };
    let Some(Stroke {
        paint: Paint::Axial { start, end, .. },
        ..
    }) = &shape.stroke
    else {
        panic!("{:?}", shape.stroke);
    };
    assert_eq!(
        (*start, *end),
        (at(5_000.0, 10_000.0), at(25_000.0, 10_000.0))
    );
}

/// Each pattern's tile puts its foreground where the canvas's CSS background
/// shows it: at points across the element's box, away from the edges of its
/// dots, stripes and lines, the tile and CSS agree.
#[test]
fn a_pattern_s_tile_shows_its_foreground_where_the_canvas_does() {
    let (document, scene) = paints_scene();
    let mut compared = 0;
    for (id, pattern, scale, is_stroke) in [
        ("dots-1mm", Pattern::Dots, 1000, false),
        ("dots-2mm", Pattern::Dots, 2000, false),
        ("dots-5mm", Pattern::Dots, 5000, false),
        ("diagonal-1mm", Pattern::Diagonal, 1000, false),
        ("diagonal-3mm-wide", Pattern::Diagonal, 3000, false),
        ("grid-2mm", Pattern::Grid, 2000, false),
        ("grid-3mm-from-bottom", Pattern::Grid, 3000, false),
        ("dots-past-tile", Pattern::Dots, 500, false),
        ("dots-ellipse", Pattern::Dots, 1500, false),
        ("diagonal-triangle", Pattern::Diagonal, 2000, false),
        ("grid-polygon", Pattern::Grid, 2000, false),
        ("dots-star", Pattern::Dots, 2000, false),
        ("diagonal-rotated", Pattern::Diagonal, 2000, false),
        ("grid-translucent", Pattern::Grid, 2000, false),
        ("grid-past-20mm", Pattern::Grid, 20_000, false),
        ("dots-rounded", Pattern::Dots, 3000, false),
        ("dotted-pattern-fill", Pattern::Dots, 2000, false),
        ("outline-pattern", Pattern::Grid, 1000, true),
    ] {
        let shape = shape(&document, &scene, id);
        let paint = if is_stroke {
            &shape.stroke.as_ref().unwrap().paint
        } else {
            shape.fill.as_ref().unwrap()
        };
        let Paint::Pattern {
            pattern: kind,
            tile,
            ..
        } = paint
        else {
            panic!("{id}: {paint:?}");
        };
        assert_eq!(*kind, pattern, "{id}");
        let rect = element_box(&document, id);
        let side = f64::from(scale);
        for p in samples(rect, 61) {
            if let Some(expected) = css_pattern_foreground(pattern, side, rect, p, 15.0) {
                assert_eq!(tile_foreground(tile, p), expected, "{id} at {p:?}");
                compared += 1;
            }
        }
    }
    assert!(compared > 50_000, "{compared}");
}

/// The tile of each pattern: its side the scale within 0.5 and 20 mm, a
/// dot at least a CSS pixel in radius, diagonal stripes counted from the
/// bottom-left corner every 0.6 √2 of the scale along each axis, and a grid
/// counted from the bottom-left corner.
#[test]
fn a_pattern_s_tile_is_laid_out_in_its_box() {
    let (document, scene) = paints_scene();
    let tile = |id: &str| -> Tile {
        match shape(&document, &scene, id).fill.clone().unwrap() {
            Paint::Pattern { tile, .. } => tile,
            other => panic!("{id}: {other:?}"),
        }
    };
    let rect = |id: &str| element_box(&document, id);
    let first = |tile: &Tile| match tile.marks[0] {
        PathCommand::MoveTo(at) => at,
        ref other => panic!("{other:?}"),
    };
    // Dots from the top-left corner, the dot starting at its rightmost
    // point: a CSS pixel in radius up to 2 mm, 0.125 of the tile from 2.2.
    for (id, size, rightmost) in [
        ("dots-1mm", 1000.0, 764.583),
        ("dots-2mm", 2000.0, 1_264.583),
        ("dots-5mm", 5000.0, 3_125.0),
        ("dots-past-tile", 500.0, 514.583),
    ] {
        let tile = tile(id);
        assert_eq!(tile.origin, at(rect(id).x, rect(id).y), "{id}");
        assert_eq!(tile.size, size, "{id}");
        assert_eq!(first(&tile), at(rightmost, size / 2.0), "{id}");
    }
    let diagonal = tile("diagonal-3mm-wide");
    let wide = rect("diagonal-3mm-wide");
    assert_eq!(diagonal.origin, at(wide.x, wide.y + wide.height));
    assert_eq!(diagonal.size, 2_545.584);
    let grid = tile("grid-3mm-from-bottom");
    let box_ = rect("grid-3mm-from-bottom");
    assert_eq!(grid.origin, at(box_.x, box_.y + 14_000.0));
    assert_eq!(grid.size, 3_000.0);
    assert_eq!(tile("grid-past-20mm").size, 20_000.0);
    // Both colours stay, alpha included.
    let Some(Paint::Pattern {
        foreground,
        background,
        ..
    }) = &shape(&document, &scene, "grid-translucent").fill
    else {
        panic!();
    };
    assert_eq!(foreground.rgba, [0x2e, 0x5e, 0x4e, 0x80]);
    assert_eq!(background.rgba, [0xff, 0xff, 0xff, 0]);
}

/// Dashes are the canvas's, in micrometres, whatever the outline's width:
/// 3 mm on and 2 mm off, or 0.6 mm and 1.4 mm, from the start of each
/// subpath, with the outline's own caps and joins. Each kind's outline
/// starts where the canvas's SVG starts it, so the dashes fall where the
/// canvas draws them: a rectangle at its top-left corner, a rounded one at
/// the end of that corner, an ellipse at its rightmost point, a triangle,
/// polygon or star at its top.
#[test]
fn dashes_are_the_canvas_s_in_millimetres_whatever_the_width() {
    let (document, scene) = paints_scene();
    for (id, dash, cap, join, width) in [
        (
            "dashed-rectangle",
            [3000.0, 2000.0],
            Cap::Butt,
            Join::Miter,
            1000.0,
        ),
        (
            "dotted-rectangle-round",
            [600.0, 1400.0],
            Cap::Round,
            Join::Miter,
            1000.0,
        ),
        (
            "dashed-ellipse",
            [3000.0, 2000.0],
            Cap::Butt,
            Join::Miter,
            1000.0,
        ),
        (
            "dotted-ellipse",
            [600.0, 1400.0],
            Cap::Butt,
            Join::Miter,
            800.0,
        ),
        (
            "dashed-triangle-round",
            [3000.0, 2000.0],
            Cap::Round,
            Join::Round,
            1000.0,
        ),
        (
            "dotted-star-round",
            [600.0, 1400.0],
            Cap::Round,
            Join::Miter,
            600.0,
        ),
        (
            "dashed-path",
            [3000.0, 2000.0],
            Cap::Butt,
            Join::Miter,
            800.0,
        ),
        (
            "dashed-wide",
            [3000.0, 2000.0],
            Cap::Butt,
            Join::Miter,
            2500.0,
        ),
        (
            "dashed-line",
            [3000.0, 2000.0],
            Cap::Butt,
            Join::Miter,
            1000.0,
        ),
        (
            "dotted-line-round",
            [600.0, 1400.0],
            Cap::Round,
            Join::Miter,
            1000.0,
        ),
        (
            "dashed-line-square",
            [3000.0, 2000.0],
            Cap::Square,
            Join::Miter,
            1000.0,
        ),
        (
            "dotted-polygon",
            [600.0, 1400.0],
            Cap::Butt,
            Join::Miter,
            1000.0,
        ),
        (
            "dotted-path-two-squares",
            [600.0, 1400.0],
            Cap::Butt,
            Join::Miter,
            800.0,
        ),
        (
            "dashed-rounded",
            [3000.0, 2000.0],
            Cap::Butt,
            Join::Miter,
            1000.0,
        ),
        (
            "dashed-gradient-fill",
            [3000.0, 2000.0],
            Cap::Butt,
            Join::Miter,
            1000.0,
        ),
        (
            "dotted-pattern-fill",
            [600.0, 1400.0],
            Cap::Round,
            Join::Miter,
            1000.0,
        ),
    ] {
        let stroke = shape(&document, &scene, id).stroke.clone().unwrap();
        assert_eq!(stroke.dash, dash, "{id}");
        assert_eq!(stroke.dash_offset, 0.0, "{id}");
        assert_eq!(
            (stroke.cap, stroke.join, stroke.width),
            (cap, join, width),
            "{id}"
        );
    }
    let start = |id: &str| match shape(&document, &scene, id).outline()[0] {
        PathCommand::MoveTo(at) => at,
        ref other => panic!("{other:?}"),
    };
    let rect = |id: &str| element_box(&document, id);
    // Inside the box by half the width.
    let r = rect("dashed-rectangle");
    assert_eq!(start("dashed-rectangle"), at(r.x + 500.0, r.y + 500.0));
    let r = rect("dashed-rounded");
    assert_eq!(
        start("dashed-rounded"),
        at(r.x + 500.0 + 3_000.0, r.y + 500.0)
    );
    let r = rect("dashed-ellipse");
    assert_eq!(
        start("dashed-ellipse"),
        at(r.x + r.width - 500.0, r.centre().y)
    );
    let r = rect("dashed-triangle-round");
    assert_eq!(start("dashed-triangle-round"), at(r.centre().x, r.y));
    // Two subpaths, each starting its dots again.
    let moves = shape(&document, &scene, "dotted-path-two-squares")
        .outline()
        .iter()
        .filter(|command| matches!(command, PathCommand::MoveTo(_)))
        .count();
    assert_eq!(moves, 2);
}

/// A page's gradient or pattern background is laid out in its bleed box, as
/// the canvas lays out a shape's in its box.
#[test]
fn a_background_is_laid_out_in_the_bleed_box() {
    let document: StudioDocument = serde_json::from_value(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "background",
        "title": "Background",
        "createdAt": "2026-12-29T12:00:00Z",
        "modifiedAt": "2026-12-29T12:00:00Z",
        "pages": [
            {"id": "linear", "size": {"width": 40000, "height": 20000}, "bleed": 3000,
             "background": {"type": "linear", "angle": 90000, "stops": [
                {"offset": 0, "color": "#000000"}, {"offset": 1000, "color": "#FFFFFF"}]},
             "elements": []},
            {"id": "grid", "size": {"width": 40000, "height": 20000}, "bleed": 3000,
             "background": {"type": "pattern", "pattern": "grid", "foreground": "#000000",
                            "background": "#FFFFFF", "scale": 2000},
             "elements": []}
        ],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
    }))
    .unwrap();
    let build = |page: &str| {
        build_page(
            &document,
            page,
            &document.outputs[0],
            &SceneOptions::default(),
        )
        .unwrap()
        .background
        .unwrap()
    };
    let Paint::Axial { start, end, .. } = build("linear") else {
        panic!();
    };
    assert_eq!(
        (start, end),
        (at(-3_000.0, 10_000.0), at(43_000.0, 10_000.0))
    );
    let Paint::Pattern { tile, .. } = build("grid") else {
        panic!();
    };
    assert_eq!(tile.origin, at(-3_000.0, 23_000.0));
}

/// A stop that lies before an earlier one is moved onto the largest offset
/// before it, as CSS and SVG move it, so every backend draws the same hard
/// edge; stops keep the document's order and their colours.
#[test]
fn a_stop_before_an_earlier_one_is_moved_onto_it() {
    let document: StudioDocument = serde_json::from_value(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "stops",
        "title": "Stops",
        "createdAt": "2026-12-29T12:00:00Z",
        "modifiedAt": "2026-12-29T12:00:00Z",
        "pages": [{"id": "p", "size": {"width": 30000, "height": 20000}, "elements": [{
            "id": "r",
            "type": "rectangle",
            "transform": {"x": 5000, "y": 2500, "width": 20000, "height": 15000},
            "fill": {"type": "radial", "stops": [
                {"offset": 300, "color": "#000000"},
                {"offset": 800, "color": "#B87333"},
                {"offset": 200, "color": "#2E5E4E"},
                {"offset": 1000, "color": "#FFFFFF80"}
            ]}
        }]}],
        "stories": [],
        "fonts": [],
        "resources": [],
        "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
    }))
    .unwrap();
    let scene = build_page(
        &document,
        "p",
        &document.outputs[0],
        &SceneOptions::default(),
    )
    .unwrap();
    let Some(Item::Group(group)) = scene.items.first() else {
        panic!();
    };
    let [Item::Shape(shape)] = group.items.as_slice() else {
        panic!();
    };
    let Some(Paint::Elliptical { stops, .. }) = &shape.fill else {
        panic!("{:?}", shape.fill);
    };
    let stops: Vec<(u16, [u8; 4])> = stops
        .iter()
        .map(|stop| (stop.offset, stop.colour.rgba))
        .collect();
    assert_eq!(
        stops,
        [
            (300, [0, 0, 0, 255]),
            (800, [0xb8, 0x73, 0x33, 255]),
            (800, [0x2e, 0x5e, 0x4e, 255]),
            (1000, [255, 255, 255, 0x80]),
        ]
    );
}
