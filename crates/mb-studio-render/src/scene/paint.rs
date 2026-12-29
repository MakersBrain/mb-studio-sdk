// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where the document's gradients and patterns lie on the page (story E4-06),
//! as mb-studio's canvas lays them out: the builder turns each into a
//! gradient between points of the page
//! ([`Paint::Axial`](super::Paint::Axial) or
//! [`Paint::Elliptical`](super::Paint::Elliptical)) or a pattern's
//! [`Tile`], so that every backend draws the same paint without knowing the
//! box it came from, or which of the canvas's two readings laid it out.
//!
//! The canvas reads a gradient in one of two ways:
//!
//! - **Every shape but a path** paints its fill as a CSS background of its
//!   element's box (`ui/canvas/element-style.ts`, `fillPaint`), and the page
//!   draws no background but a solid one, which the scene reads the same
//!   way in the bleed box: a `linear-gradient` that points up at 0 and turns
//!   clockwise, whose line runs through the box's centre and is as long as
//!   it takes for its ends' perpendiculars to reach the box's corners, and a
//!   `radial-gradient(circle)` from the centre to the farthest corner
//!   ([`Layout::Css`]).
//! - **A path** paints a gradient as an SVG `linearGradient` of
//!   `objectBoundingBox` units (`ElementLayer.svelte`): the vector from the
//!   left edge to the right one in the unit square of the box its geometry
//!   spans, turned clockwise about the square's centre, the square then
//!   stretched to the box, so that the gradient keeps its angle in the
//!   square and not on the page ([`Layout::UnitSquare`]). A radial gradient
//!   is the ellipse inscribed in that box, SVG's default `radialGradient`,
//!   as the projection's drawings print it (`project/drawing.rs`); the canvas
//!   draws a path's radial gradient as a linear one, a defect of the canvas.
//!
//! A pattern is laid out the same way in both: as the CSS background of the
//! canvas, in the box the gradient would be.

use std::f64::consts::SQRT_2;

use super::build::{coordinate, point};
use super::types::{PathCommand, Pattern, Point, Rect, Tile};

/// How far along its tangent a cubic curve's control point lies from each
/// end of a quarter of a circle, as a fraction of the radius (see
/// `outline.rs`).
const KAPPA: f64 = 0.552_284_749_830_793_4;

/// A CSS pixel, 1/96 inch, in micrometres: the canvas draws a pattern's dot
/// at least this far across from its centre.
pub(super) const CSS_PIXEL: f64 = 25_400.0 / 96.0;

/// The side of a pattern's square tile as the canvas draws it, in
/// micrometres: the document's scale, permille of the 1 mm default, from 0.5
/// to 20 mm (`fillPaint`, as the inspector and the projection's drawings
/// clamp it too).
pub(super) const PATTERN_SIZES: (u64, u64) = (500, 20_000);

/// How a gradient of the document is laid out, and in which box.
#[derive(Debug, Clone, Copy)]
pub(super) enum Layout {
    /// As CSS lays a background out in the box: every shape but a path, in
    /// its element's box, and the page's background, in its bleed box.
    Css(Rect),
    /// As SVG lays a paint of `objectBoundingBox` units out in the unit
    /// square of the box: a path, in the box its geometry spans
    /// ([`path_box`]).
    UnitSquare(Rect),
}

impl Layout {
    /// The box the paint is laid out in.
    pub(super) fn rect(self) -> Rect {
        match self {
            Self::Css(rect) | Self::UnitSquare(rect) => rect,
        }
    }
}

/// The sine and cosine of an angle in millidegrees, clockwise on the page,
/// exact at each quarter turn, with libm's sines and cosines otherwise, so
/// that a native build and the WebAssembly engine lay a gradient out, and
/// turn a glyph along a path (story E4-13), alike.
pub(super) fn sin_cos(millidegrees: i64) -> (f64, f64) {
    match millidegrees.rem_euclid(360_000) {
        0 => (0.0, 1.0),
        90_000 => (1.0, 0.0),
        180_000 => (0.0, -1.0),
        270_000 => (-1.0, 0.0),
        turned => {
            // At most 359,999, far inside f64's exact integers.
            #[allow(clippy::cast_precision_loss)]
            let radians = (turned as f64 / 1000.0).to_radians();
            (libm::sin(radians), libm::cos(radians))
        }
    }
}

/// A linear gradient of the document at `angle`, in millidegrees, laid out
/// as `layout` says: where offset 0 and offset 1000 lie, for a
/// [`Paint::Axial`](super::Paint::Axial). `None` past
/// [`MAX_COORDINATE`](super::MAX_COORDINATE).
pub(super) fn linear(angle: i64, layout: Layout) -> Option<(Point, Point)> {
    let (sin, cos) = sin_cos(angle);
    match layout {
        // CSS's gradient line: through the centre, pointing up at 0 and
        // turning clockwise, as long as `|w sin| + |h cos|`.
        Layout::Css(rect) => {
            let centre = rect.centre();
            let half = (rect.width * sin.abs() + rect.height * cos.abs()) / 2.0;
            let (dx, dy) = (sin * half, -cos * half);
            Some((
                point(centre.x - dx, centre.y - dy)?,
                point(centre.x + dx, centre.y + dy)?,
            ))
        }
        // SVG's vector from (0, 0) to (1, 0) of the unit square, turned by
        // `rotate(angle .5 .5)`, then stretched to the box. Its offset
        // changes square to the stretched vector `(cos / w, sin / h)`, `g`,
        // so it is 1000 at `start + g / |g|^2`.
        Layout::UnitSquare(rect) => {
            let start = Point {
                x: rect.x + rect.width * (0.5 - 0.5 * cos + 0.5 * sin),
                y: rect.y + rect.height * (0.5 - 0.5 * sin - 0.5 * cos),
            };
            let (gx, gy) = (cos / rect.width, sin / rect.height);
            let length = gx * gx + gy * gy;
            Some((
                point(start.x, start.y)?,
                point(start.x + gx / length, start.y + gy / length)?,
            ))
        }
    }
}

/// A radial gradient of the document laid out as `layout` says: its
/// centre, which is its focus too, and its two radii, for a
/// [`Paint::Elliptical`](super::Paint::Elliptical): a circle to the box's
/// farthest corner for CSS, the ellipse inscribed in the box for SVG. `None`
/// past [`MAX_COORDINATE`](super::MAX_COORDINATE).
pub(super) fn radial(layout: Layout) -> Option<(Point, Point, Point)> {
    let rect = layout.rect();
    let centre = rect.centre();
    let (rx, ry) = match layout {
        Layout::Css(_) => {
            let radius = rect.width.hypot(rect.height) / 2.0;
            (radius, radius)
        }
        Layout::UnitSquare(_) => (rect.width / 2.0, rect.height / 2.0),
    };
    Some((point(centre.x, centre.y)?, point(rx, 0.0)?, point(0.0, ry)?))
}

/// The tile of a pattern of the document with `scale`, permille of the
/// default 1 mm, laid out in `rect` as the canvas's CSS background lays it
/// out (`element-style.ts`, `fillPaint`), with the tile side `s` the scale
/// in micrometres within [`PATTERN_SIZES`]:
///
/// - **`dots`**: `radial-gradient(circle, foreground 0 max(1px, 0.12s),
///   transparent max(1px, 0.13s)) 0 0 / s s` over the background, so a tile
///   `s` wide from the box's top-left corner, with a dot at its centre whose
///   edge lies halfway along CSS's blur from its foreground to transparent:
///   a radius of `(max(1px, 0.12s) + max(1px, 0.13s)) / 2`, a CSS pixel
///   ([`CSS_PIXEL`]) for every tile up to 2.04 mm and `0.125s` from 2.2 mm.
/// - **`diagonal`**: `repeating-linear-gradient(45deg, background 0 0.4s,
///   foreground 0.4s 0.6s)`, stripes from top left to bottom right, 0.2s of
///   foreground every 0.6s across, counted from the box's bottom-left
///   corner, where the gradient starts: a tile `0.6 √2 s` wide from that
///   corner holds a stripe across its top-right corner and one along its
///   diagonal, below it.
/// - **`grid`**: `repeating-linear-gradient(0deg, transparent 0 0.9s,
///   foreground 0.9s s)` over `repeating-linear-gradient(90deg, background
///   0 0.9s, foreground 0.9s s)`, lines 0.1s wide every `s`, counted up from
///   the box's bottom edge and right from its left edge: a tile `s` wide
///   from the bottom-left corner holds a line along its top and one down its
///   right side.
///
/// `None` past [`MAX_COORDINATE`](super::MAX_COORDINATE).
pub(super) fn tile(pattern: Pattern, scale: u64, rect: Rect) -> Option<Tile> {
    // A whole number of micrometres from 500 to 20,000.
    #[allow(clippy::cast_precision_loss)]
    let side = scale.clamp(PATTERN_SIZES.0, PATTERN_SIZES.1) as f64;
    let bottom_left = point(rect.x, rect.y + rect.height)?;
    let rectangle = |left: f64, top: f64, right: f64, bottom: f64| {
        polygon(&[(left, top), (right, top), (right, bottom), (left, bottom)])
    };
    Some(match pattern {
        Pattern::Dots => {
            let radius = f64::midpoint(CSS_PIXEL.max(0.12 * side), CSS_PIXEL.max(0.13 * side));
            Tile {
                origin: point(rect.x, rect.y)?,
                size: side,
                marks: circle(side / 2.0, radius)?,
            }
        }
        Pattern::Diagonal => {
            let size = coordinate(0.6 * SQRT_2 * side)?;
            // The stripe along the diagonal is a third of the tile across,
            // and the one in the corner the rest of it, so that each meets
            // the next tile's other stripe exactly.
            let third = coordinate(size / 3.0)?;
            let rest = coordinate(size - third)?;
            let mut marks = polygon(&[(rest, 0.0), (size, 0.0), (size, third)])?;
            marks.extend(polygon(&[
                (0.0, 0.0),
                (size, size),
                (rest, size),
                (0.0, third),
            ])?);
            Tile {
                origin: bottom_left,
                size,
                marks,
            }
        }
        Pattern::Grid => {
            let line = coordinate(0.1 * side)?;
            let mut marks = rectangle(0.0, 0.0, side, line)?;
            marks.extend(rectangle(side - line, line, side, side)?);
            Tile {
                origin: bottom_left,
                size: side,
                marks,
            }
        }
    })
}

/// A closed polygon through `corners`, in order.
fn polygon(corners: &[(f64, f64)]) -> Option<Vec<PathCommand>> {
    let mut commands = Vec::with_capacity(corners.len() + 1);
    for (index, &(x, y)) in corners.iter().enumerate() {
        let at = point(x, y)?;
        commands.push(match index {
            0 => PathCommand::MoveTo(at),
            _ => PathCommand::LineTo(at),
        });
    }
    commands.push(PathCommand::Close);
    Some(commands)
}

/// A circle of `radius` about (`centre`, `centre`): four cubic curves from
/// its rightmost point, clockwise on the page, as `outline.rs` draws an
/// ellipse.
fn circle(centre: f64, radius: f64) -> Option<Vec<PathCommand>> {
    let k = radius * KAPPA;
    let at = |x: f64, y: f64| point(centre + x, centre + y);
    Some(vec![
        PathCommand::MoveTo(at(radius, 0.0)?),
        PathCommand::CubicTo(at(radius, k)?, at(k, radius)?, at(0.0, radius)?),
        PathCommand::CubicTo(at(-k, radius)?, at(-radius, k)?, at(-radius, 0.0)?),
        PathCommand::CubicTo(at(-radius, -k)?, at(-k, -radius)?, at(0.0, -radius)?),
        PathCommand::CubicTo(at(k, -radius)?, at(radius, -k)?, at(radius, 0.0)?),
        PathCommand::Close,
    ])
}

/// The box a path's paints are laid out in: the box its geometry spans, as
/// SVG's `objectBoundingBox` reads it (the curves' extremes, not their
/// control points, and every point a move goes to), or the element's box
/// `bounds` when its geometry spans no width or no height, where SVG would
/// paint nothing with such a gradient.
pub(super) fn path_box(commands: &[PathCommand], bounds: Rect) -> Rect {
    let mut span = Span::default();
    let mut current = Point { x: 0.0, y: 0.0 };
    let mut start = current;
    for command in commands {
        match *command {
            PathCommand::MoveTo(to) => {
                span.add(to);
                start = to;
                current = to;
            }
            PathCommand::LineTo(to) => {
                span.add(to);
                current = to;
            }
            PathCommand::QuadTo(control, to) => {
                span.add(to);
                for t in [
                    quadratic_extreme(current.x, control.x, to.x),
                    quadratic_extreme(current.y, control.y, to.y),
                ]
                .into_iter()
                .flatten()
                {
                    span.add(quadratic_at(current, control, to, t));
                }
                current = to;
            }
            PathCommand::CubicTo(first, second, to) => {
                span.add(to);
                let roots = cubic_extremes(current.x, first.x, second.x, to.x)
                    .into_iter()
                    .chain(cubic_extremes(current.y, first.y, second.y, to.y))
                    .flatten();
                for t in roots {
                    span.add(cubic_at(current, first, second, to, t));
                }
                current = to;
            }
            PathCommand::Close => current = start,
        }
    }
    match span.rect() {
        Some(rect) if rect.width > 0.0 && rect.height > 0.0 => rect,
        _ => bounds,
    }
}

/// The smallest upright rectangle round the points added to it.
#[derive(Default)]
struct Span {
    corners: Option<(Point, Point)>,
}

impl Span {
    fn add(&mut self, at: Point) {
        self.corners = Some(match self.corners {
            None => (at, at),
            Some((low, high)) => (
                Point {
                    x: low.x.min(at.x),
                    y: low.y.min(at.y),
                },
                Point {
                    x: high.x.max(at.x),
                    y: high.y.max(at.y),
                },
            ),
        });
    }

    fn rect(&self) -> Option<Rect> {
        let (low, high) = self.corners?;
        Some(Rect {
            x: low.x,
            y: low.y,
            width: high.x - low.x,
            height: high.y - low.y,
        })
    }
}

/// Where between its ends, strictly, a quadratic curve along one axis turns.
pub(super) fn quadratic_extreme(from: f64, control: f64, to: f64) -> Option<f64> {
    let denominator = from - 2.0 * control + to;
    let t = (from - control) / denominator;
    (denominator != 0.0 && t > 0.0 && t < 1.0).then_some(t)
}

fn quadratic_at(from: Point, control: Point, to: Point, t: f64) -> Point {
    let u = 1.0 - t;
    Point {
        x: u * u * from.x + 2.0 * u * t * control.x + t * t * to.x,
        y: u * u * from.y + 2.0 * u * t * control.y + t * t * to.y,
    }
}

/// Where between its ends, strictly, a cubic curve along one axis turns: the
/// roots of its derivative, `a t^2 + b t + c`, inside (0, 1).
///
/// They are found as `q / a` and `c / q`, where `q` is
/// `-(b + sqrt(b^2 - 4ac)) / 2` with the square root given `b`'s sign, which
/// takes no difference of two near numbers, as `(-b +- sqrt(b^2 - 4ac)) / 2a`
/// does when `a` is small. For a quadratic curve drawn as a cubic, `a` is
/// zero but for rounding: `c / q` is then the quadratic's turn, `-c / b`, and
/// `q / a` lies far outside, or is not a number where `a` is zero.
pub(super) fn cubic_extremes(p0: f64, p1: f64, p2: f64, p3: f64) -> [Option<f64>; 2] {
    let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let b = 2.0 * (p0 - 2.0 * p1 + p2);
    let c = p1 - p0;
    let inside = |t: f64| (t > 0.0 && t < 1.0).then_some(t);
    let discriminant = b * b - 4.0 * a * c;
    if discriminant < 0.0 {
        return [None, None];
    }
    let q = -0.5 * (b + discriminant.sqrt().copysign(b));
    [inside(q / a), inside(c / q)]
}

fn cubic_at(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    Point {
        x: a * p0.x + b * p1.x + c * p2.x + d * p3.x,
        y: a * p0.y + b * p1.y + c * p2.y + d * p3.y,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CSS_PIXEL, KAPPA, Layout, Pattern, Point, Rect, linear, path_box, radial, sin_cos, tile,
    };
    use crate::scene::PathCommand;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn at(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn kappa_is_four_thirds_of_root_two_less_one() {
        assert!((KAPPA - 4.0 / 3.0 * (2f64.sqrt() - 1.0)).abs() < 1e-15);
    }

    #[test]
    fn quarter_turns_are_exact() {
        assert_eq!(sin_cos(0), (0.0, 1.0));
        assert_eq!(sin_cos(90_000), (1.0, 0.0));
        assert_eq!(sin_cos(-90_000), (-1.0, 0.0));
        assert_eq!(sin_cos(360_000), (0.0, 1.0));
        assert_eq!(sin_cos(180_000), (0.0, -1.0));
        let (sin, cos) = sin_cos(30_000);
        assert!((sin - 0.5).abs() < 1e-15 && (cos - 3f64.sqrt() / 2.0).abs() < 1e-15);
    }

    /// CSS: up at 0, right at 90, and at 45 in a box twice as wide as it is
    /// high, from the bottom-left corner's perpendicular to the top-right
    /// one's, a line `(w + h) / √2` long through the centre.
    #[test]
    fn a_css_gradient_points_up_at_0_and_turns_clockwise() {
        let box_ = rect(0.0, 0.0, 2000.0, 1000.0);
        assert_eq!(
            linear(0, Layout::Css(box_)),
            Some((at(1000.0, 1000.0), at(1000.0, 0.0)))
        );
        assert_eq!(
            linear(90_000, Layout::Css(box_)),
            Some((at(0.0, 500.0), at(2000.0, 500.0)))
        );
        assert_eq!(
            linear(-90_000, Layout::Css(box_)),
            Some((at(2000.0, 500.0), at(0.0, 500.0)))
        );
        let (start, end) = linear(45_000, Layout::Css(box_)).unwrap();
        // 3000 / √2 / 2 along (1, -1) / √2 from the centre: 750 each way.
        assert_eq!((start, end), (at(250.0, 1250.0), at(1750.0, -250.0)));
        // The bottom-left corner lies on offset 0's perpendicular, the
        // top-right one on offset 1000's.
        let axis = (end.x - start.x, end.y - start.y);
        let offset = |p: Point| {
            ((p.x - start.x) * axis.0 + (p.y - start.y) * axis.1)
                / (axis.0 * axis.0 + axis.1 * axis.1)
        };
        assert!(offset(at(0.0, 1000.0)).abs() < 1e-12);
        assert!((offset(at(2000.0, 0.0)) - 1.0).abs() < 1e-12);
    }

    /// SVG in the unit square: right at 0 and down at 90 across the whole
    /// box, and at 45 in a box twice as wide as high turned in the square,
    /// not on the page: its offset is 500 along the square's other diagonal,
    /// from the box's bottom-left corner to its top-right one, not square to
    /// the gradient on the page.
    #[test]
    fn a_path_s_gradient_turns_in_the_unit_square_of_its_box() {
        let box_ = rect(100.0, 200.0, 2000.0, 1000.0);
        assert_eq!(
            linear(0, Layout::UnitSquare(box_)),
            Some((at(100.0, 200.0), at(2100.0, 200.0)))
        );
        assert_eq!(
            linear(90_000, Layout::UnitSquare(box_)),
            Some((at(2100.0, 200.0), at(2100.0, 1200.0)))
        );
        let (start, end) = linear(45_000, Layout::UnitSquare(box_)).unwrap();
        let axis = (end.x - start.x, end.y - start.y);
        let offset = |x: f64, y: f64| {
            let p = at(100.0 + 2000.0 * x, 200.0 + 1000.0 * y);
            ((p.x - start.x) * axis.0 + (p.y - start.y) * axis.1)
                / (axis.0 * axis.0 + axis.1 * axis.1)
        };
        let half = std::f64::consts::FRAC_1_SQRT_2;
        // In the square, `rotate(45 .5 .5)` turns the vector from (0, 0) to
        // (1, 0) about the centre, so it runs from (0.5, 0.5 - √2/2) to
        // (0.5 + √2/2, 0.5).
        for (x, y, expected) in [
            (0.5, 0.5 - half, 0.0),
            (0.5 + half, 0.5, 1.0),
            (0.0, 1.0, 0.5),
            (1.0, 0.0, 0.5),
            (0.5, 0.5, 0.5),
            (0.0, 0.0, 0.5 - half),
            (1.0, 1.0, 0.5 + half),
        ] {
            assert!((offset(x, y) - expected).abs() < 1e-6, "{x}, {y}");
        }
    }

    #[test]
    fn a_radial_gradient_is_a_circle_to_the_farthest_corner_or_the_inscribed_ellipse() {
        let box_ = rect(0.0, 0.0, 6000.0, 8000.0);
        assert_eq!(
            radial(Layout::Css(box_)),
            Some((at(3000.0, 4000.0), at(5000.0, 0.0), at(0.0, 5000.0)))
        );
        assert_eq!(
            radial(Layout::UnitSquare(box_)),
            Some((at(3000.0, 4000.0), at(3000.0, 0.0), at(0.0, 4000.0)))
        );
    }

    #[test]
    fn a_pattern_s_tile_is_its_scale_within_half_a_millimetre_and_20() {
        let box_ = rect(1000.0, 2000.0, 9000.0, 7000.0);
        let size = |scale| tile(Pattern::Grid, scale, box_).unwrap().size;
        assert_eq!(size(1), 500.0);
        assert_eq!(size(500), 500.0);
        assert_eq!(size(2500), 2500.0);
        assert_eq!(size(20_000), 20_000.0);
        assert_eq!(size(100_000), 20_000.0);
        // Diagonal stripes repeat every 0.6 s across, so 0.6 √2 s along
        // either axis.
        assert_eq!(tile(Pattern::Diagonal, 1000, box_).unwrap().size, 848.528);
    }

    #[test]
    fn a_dot_is_at_least_a_css_pixel_across_from_its_centre() {
        let box_ = rect(0.0, 0.0, 9000.0, 7000.0);
        // The circle starts at its rightmost point, the tile's centre plus
        // its radius.
        let radius = |scale| {
            let tile = tile(Pattern::Dots, scale, box_).unwrap();
            match tile.marks[0] {
                PathCommand::MoveTo(at) => at.x - tile.size / 2.0,
                ref other => panic!("{other:?}"),
            }
        };
        assert!((CSS_PIXEL - 264.583_333).abs() < 1e-6);
        assert!((radius(1000) - 264.583).abs() < 1e-9);
        assert!((radius(2000) - 264.583).abs() < 1e-9);
        // 0.12 s is 252 and 0.13 s 273: halfway between a pixel and 273.
        assert!((radius(2100) - 268.792).abs() < 1e-9);
        assert!((radius(4000) - 500.0).abs() < 1e-9);
        assert!((radius(20_000) - 2500.0).abs() < 1e-9);
    }

    #[test]
    fn a_path_s_box_is_what_its_geometry_spans() {
        let bounds = rect(0.0, 0.0, 100.0, 100.0);
        // A quadratic curve from (10, 50) to (90, 50) through (50, 10)
        // turns at y 30, not at its control point's 10.
        let commands = [
            PathCommand::MoveTo(at(10.0, 50.0)),
            PathCommand::QuadTo(at(50.0, 10.0), at(90.0, 50.0)),
            PathCommand::LineTo(at(90.0, 60.0)),
            PathCommand::Close,
        ];
        assert_eq!(path_box(&commands, bounds), rect(10.0, 30.0, 80.0, 30.0));
        // A cubic curve's extremes: from (0, 0) to (30, 0) through
        // (0, 40) and (30, 40) bulges to y 30 at its middle.
        let commands = [
            PathCommand::MoveTo(at(0.0, 0.0)),
            PathCommand::CubicTo(at(0.0, 40.0), at(30.0, 40.0), at(30.0, 0.0)),
        ];
        assert_eq!(path_box(&commands, bounds), rect(0.0, 0.0, 30.0, 30.0));
        // A straight line spans no height: the element's box.
        let commands = [
            PathCommand::MoveTo(at(0.0, 5.0)),
            PathCommand::LineTo(at(30.0, 5.0)),
        ];
        assert_eq!(path_box(&commands, bounds), bounds);
        assert_eq!(path_box(&[], bounds), bounds);
    }

    /// A quadratic curve drawn as a cubic, as an editor that knows only
    /// cubics draws it, turns where the quadratic does: its derivative's
    /// square term is zero but for rounding, which a root found as
    /// `(-b +- sqrt(b^2 - 4ac)) / 2a` loses.
    #[test]
    fn a_quadratic_drawn_as_a_cubic_turns_where_the_quadratic_does() {
        let bounds = rect(0.0, 0.0, 1.0, 1.0);
        for (start, control, end) in [
            (0.0, 30_000.0, 7_500.0),
            (1_234.567, 98_765.432_1, 4_321.987),
            (-12_345.678, 33_333.333, -11_111.111),
        ] {
            // Along the line through the origin at 3 across to 4 up.
            let along = |u: f64| at(0.6 * u, 0.8 * u);
            let commands = [
                PathCommand::MoveTo(along(start)),
                PathCommand::CubicTo(
                    along(start + 2.0 * (control - start) / 3.0),
                    along(end + 2.0 * (control - end) / 3.0),
                    along(end),
                ),
            ];
            let turn = (start - control) / (start - 2.0 * control + end);
            let farthest =
                start + 2.0 * turn * (1.0 - turn) * (control - start) + turn * turn * (end - start);
            let span = path_box(&commands, bounds);
            assert!(
                (span.height - 0.8 * (farthest - start.min(end))).abs() < 1e-6,
                "{span:?}: the curve reaches {farthest} along its line"
            );
        }
    }
}
