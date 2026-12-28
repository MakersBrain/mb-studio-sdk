// SPDX-License-Identifier: AGPL-3.0-or-later
//! The geometry of the shape kinds, as mb-studio's canvas draws them (story
//! E4-05): a rectangle's corner radius, the corners of a polygon or a star,
//! and where a line runs. The builder puts what these give in each shape's
//! [`Geometry`]; [`Shape::outline`](super::Shape::outline) turns a shape into
//! the path every backend fills and strokes.

use std::f64::consts::PI;

use crate::model::generated::{Stroke as DocumentStroke, StrokeCap, StrokeDash};

use super::build::{coordinate, point};
use super::types::{FillRule, Geometry, PathCommand, Point, Rect};

/// The greatest height, in micrometres, of a line's box of no height: v6
/// refuses 0, and 1 or 2 keeps any centre whole (mb-studio's `NO_HEIGHT`,
/// story E3-52, which `project/drawing.rs` and `tools/convert-v5` read too).
pub(super) const NO_HEIGHT: f64 = 2.0;

/// A rectangle's corner radius as the canvas draws it: the document's, at
/// most half the shorter side of its box (`element-style.ts`,
/// `cornerRadiusMm`), as the projection's drawing writes it. `None` for a
/// radius further from 0 than [`MAX_COORDINATE`](super::MAX_COORDINATE).
pub(super) fn corner_radius(radius: f64, bounds: Rect) -> Option<f64> {
    coordinate(radius.min(bounds.width.min(bounds.height) / 2.0).max(0.0))
}

/// Where a line runs (story E4-05, task 3, and decision 4 of the E4
/// stories, as story E3-52 reads a line): the segment through the middle of
/// its box, from its left edge to its right edge. Writers write a line in a
/// box of no height, at most [`NO_HEIGHT`]. A box with a height comes from
/// older data, written before E3-52: there a solid line with butt caps,
/// which v5 drew itself, is the box's diagonal, from the top-left corner to
/// the bottom-right one, as v5 printed it; any other line, dashed, dotted or
/// with round or square caps, which v5 printed as a drawing, still runs
/// through the middle of its box. The group's rotation turns either about
/// the box's centre, which both pass through. `None` past
/// [`MAX_COORDINATE`](super::MAX_COORDINATE).
pub(super) fn line(bounds: Rect, stroke: &DocumentStroke) -> Option<Geometry> {
    let diagonal = bounds.height > NO_HEIGHT
        && stroke.dash == StrokeDash::Solid
        && stroke.cap == StrokeCap::Butt;
    let right = bounds.x + bounds.width;
    let (from, to) = if diagonal {
        (
            point(bounds.x, bounds.y)?,
            point(right, bounds.y + bounds.height)?,
        )
    } else {
        let middle = bounds.y + bounds.height / 2.0;
        (point(bounds.x, middle)?, point(right, middle)?)
    };
    Some(Geometry::Line { from, to })
}

/// What the corners of a polygon or a star are drawn from, in the editor's
/// units, as mb-studio's `shapeVertices` reads them
/// (`core/geometry/shape-geometry.ts`): the scene and the projection's
/// drawings (`project/drawing.rs`) both draw from [`Corners::unit_points`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Corners {
    /// A star, whose every other corner lies on its inner radius.
    pub(crate) star: bool,
    /// A polygon's sides or a star's points, drawn as 3 to 24 though the
    /// schema allows 64, as the canvas draws them.
    pub(crate) sides: i64,
    /// A star's inner radius, as a fraction of its outer one, drawn as 0.1
    /// to 0.9.
    pub(crate) inner_radius: f64,
    /// How far towards the neighbouring corners each corner's rounding
    /// starts, as a fraction of its radius, drawn as 0 to 0.45: 0, not
    /// rounded.
    pub(crate) rounded: f64,
    /// How far each corner's radius varies, as a fraction, drawn as 0 to
    /// 0.45.
    pub(crate) random_amount: f64,
    /// The seed of that variation.
    pub(crate) random_seed: u32,
}

/// A count of thousandths as a whole: permille as the editor's fraction, or
/// micrometres as millimetres. The scene and the projection's drawings
/// (`project/drawing.rs`) share it.
pub(crate) fn fraction(thousandths: i64) -> f64 {
    // Permille and micrometres are far inside f64's exact integers.
    #[allow(clippy::cast_precision_loss)]
    let value = thousandths as f64;
    value / 1000.0
}

impl Corners {
    /// How far each corner's rounding reaches, as `shapeVertices` clamps it.
    fn rounding(self) -> f64 {
        self.rounded.clamp(0.0, 0.45)
    }

    /// `shapeVertices`: the corners as fractions of the box, x of its width
    /// and y of its height, the first at the top centre and the rest
    /// clockwise on the page, each on the ellipse inscribed in the box, a
    /// star's every other one on its inner radius, each radius varied by the
    /// editor's generator from the seed. A rounded shape has three points
    /// per corner: where its rounding starts, the corner, and where it ends.
    /// The sines and cosines are the `libm` crate's, so that a native build
    /// and the WebAssembly engine compute the same corners.
    pub(crate) fn unit_points(self) -> Vec<(f64, f64)> {
        let sides = self.sides.clamp(3, 24);
        let count = if self.star { sides * 2 } else { sides };
        let rounded = self.rounding();
        let random = self.random_amount.clamp(0.0, 0.45);
        let mut seed = self.random_seed;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed) / 4_294_967_296.0
        };
        // At most 48 corners: exact in f64.
        #[allow(clippy::cast_precision_loss)]
        let total = count as f64;
        let mut points = Vec::new();
        for index in 0..count {
            let base = if self.star && index % 2 == 1 {
                self.inner_radius.clamp(0.1, 0.9)
            } else {
                1.0
            };
            let radius = base * (1.0 - random + next() * random * 2.0);
            #[allow(clippy::cast_precision_loss)]
            let angle = -PI / 2.0 + (index as f64 * PI * 2.0) / total;
            let vertex = (
                0.5 + libm::cos(angle) * radius * 0.5,
                0.5 + libm::sin(angle) * radius * 0.5,
            );
            if rounded == 0.0 {
                points.push(vertex);
            } else {
                let previous = angle - (PI * 2.0) / total;
                let following = angle + (PI * 2.0) / total;
                let before = radius * (1.0 - rounded);
                points.push((
                    0.5 + libm::cos(previous) * before * 0.5,
                    0.5 + libm::sin(previous) * before * 0.5,
                ));
                points.push(vertex);
                points.push((
                    0.5 + libm::cos(following) * before * 0.5,
                    0.5 + libm::sin(following) * before * 0.5,
                ));
            }
        }
        points
    }
}

/// The geometry of a polygon or a star in `bounds`, as the canvas draws its
/// outline (`shapePathData`): a [`Geometry::Polygon`] through its corners,
/// or, rounded, a [`Geometry::Path`] that runs from where the first corner's
/// rounding starts, round each corner as a quadratic curve through it, and
/// straight on to where the next corner's starts. `None` past
/// [`MAX_COORDINATE`](super::MAX_COORDINATE).
pub(super) fn polygon(corners: Corners, bounds: Rect) -> Option<Geometry> {
    let points = corners
        .unit_points()
        .into_iter()
        .map(|(x, y)| point(bounds.x + x * bounds.width, bounds.y + y * bounds.height))
        .collect::<Option<Vec<Point>>>()?;
    if corners.rounding() == 0.0 {
        return Some(Geometry::Polygon { points });
    }
    let mut commands = Vec::with_capacity(points.len() / 3 * 2 + 2);
    commands.push(PathCommand::MoveTo(points[0]));
    for index in (0..points.len()).step_by(3) {
        commands.push(PathCommand::QuadTo(points[index + 1], points[index + 2]));
        commands.push(PathCommand::LineTo(points[(index + 3) % points.len()]));
    }
    commands.push(PathCommand::Close);
    Some(Geometry::Path {
        commands,
        fill_rule: FillRule::Nonzero,
    })
}

#[cfg(test)]
mod tests {
    use super::{Corners, PI, fraction};

    fn corners(star: bool, sides: i64, rounded: f64) -> Corners {
        Corners {
            star,
            sides,
            inner_radius: 0.5,
            rounded,
            random_amount: 0.0,
            random_seed: 1,
        }
    }

    /// A hexagon's corners: the first at the top centre, then clockwise on
    /// the page, each on the circle inscribed in the unit box.
    #[test]
    fn a_polygon_starts_at_the_top_centre_and_turns_clockwise() {
        let points = corners(false, 6, 0.0).unit_points();
        assert_eq!(points.len(), 6);
        for (index, (x, y)) in points.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let angle = -PI / 2.0 + index as f64 * PI / 3.0;
            assert!((x - (0.5 + angle.cos() / 2.0)).abs() < 1e-12, "{index}");
            assert!((y - (0.5 + angle.sin() / 2.0)).abs() < 1e-12, "{index}");
        }
        assert_eq!(points[0], (0.5, 0.0));
        // The second corner is right of the first and below it.
        assert!(points[1].0 > 0.5 && points[1].1 > 0.0);
    }

    /// A star's every other corner lies on its inner radius; a rounded
    /// shape has three points per corner; the sides are drawn as 3 to 24.
    #[test]
    fn stars_rounding_and_the_number_of_sides_are_drawn_as_the_canvas_draws_them() {
        let star = corners(true, 5, 0.0).unit_points();
        assert_eq!(star.len(), 10);
        let radius = |(x, y): (f64, f64)| (x - 0.5).hypot(y - 0.5);
        assert!((radius(star[0]) - 0.5).abs() < 1e-12);
        assert!((radius(star[1]) - 0.25).abs() < 1e-12);
        assert_eq!(corners(false, 5, 0.2).unit_points().len(), 15);
        assert_eq!(corners(false, 64, 0.0).unit_points().len(), 24);
        assert_eq!(corners(false, 1, 0.0).unit_points().len(), 3);
        assert_eq!(corners(true, 64, 0.0).unit_points().len(), 48);
        assert_eq!(fraction(450), 0.45);
    }
}
