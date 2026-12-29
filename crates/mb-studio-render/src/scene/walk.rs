// SPDX-License-Identifier: AGPL-3.0-or-later
//! Distances along a path (story E4-13), which text set along the path is
//! placed by, as SVG's `textPath` places it: the path's length, and the
//! point and the tangent at a distance along it.
//!
//! - **Length.** Every subpath's, one after the other, in the commands'
//!   order: a move starts a new subpath and adds nothing, as SVG's path
//!   length leaves out the jump between subpaths, so text runs on from the
//!   end of one subpath to the start of the next. A close adds the line
//!   back to its subpath's start. A command before any move starts at
//!   (0, 0), as [`path_box`](super::paint::path_box) reads it. A v6 path has
//!   no arcs: its commands are moves, lines, quadratic and cubic curves and
//!   closes.
//! - **Curves** are measured as curves, not as the chords of a flattening.
//!   Each is first cut where it turns along either axis, where that axis's
//!   derivative is zero, found as a path's box finds it
//!   ([`cubic_extremes`](super::paint::cubic_extremes)): so where a curve
//!   stops and turns back, at a cusp or along its own line, and its speed
//!   has a corner that no polynomial rule follows, a piece ends. Each part
//!   is then cut in halves until a five-point Gauss-Legendre rule gives the
//!   same length for a piece as for its two halves, within 10^-12 of the
//!   piece's length or 10^-6 µm, and a distance within a piece is found on
//!   the curve by Newton's method on the same rule. So a point lies on the
//!   curve itself and its tangent is the curve's derivative there. On this
//!   module's tests a length is within a nanometre of the curve's, and a
//!   point within a nanometre of the distance asked; within a picometre
//!   where a cubic turns back, at a cusp anywhere on its parameter or along
//!   its line. Chromium measures a path with Skia's `SkContourMeasure`,
//!   which measures the chords of a flattening in the path's own units;
//!   drawn in micrometres, it is within a micrometre of these lengths on the
//!   curves of `fixtures/scene/text-path/`.
//! - **Tangent.** At a point where a curve's derivative is zero, such as an
//!   end whose control point lies on it or a cusp, the direction its next
//!   derivative gives, as the curve leaves the point; a piece of a single
//!   point has no length and is passed over. At a distance where two
//!   segments meet, the first one's.
//!
//! Only additions, multiplications, divisions and square roots, which IEEE
//! 754 rounds exactly, are used, so a native build and the WebAssembly
//! engine measure a path alike.

use super::paint::{cubic_extremes, quadratic_extreme};
use super::types::{PathCommand, Point};

/// The nodes of the five-point Gauss-Legendre rule on -1 to 1.
const NODES: [f64; 5] = [
    -0.906_179_845_938_664,
    -0.538_469_310_105_683_1,
    0.0,
    0.538_469_310_105_683_1,
    0.906_179_845_938_664,
];

/// The weights of the five-point Gauss-Legendre rule, which add up to 2.
const WEIGHTS: [f64; 5] = [
    0.236_926_885_056_189_08,
    0.478_628_670_499_366_47,
    0.568_888_888_888_888_9,
    0.478_628_670_499_366_47,
    0.236_926_885_056_189_08,
];

/// How deep a curve is cut in halves at most: a piece of a 2^-24th of the
/// curve's parameter is measured as it is.
const MAX_DEPTH: u32 = 24;

/// One segment of a path.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Curve {
    Line([Point; 2]),
    Quad([Point; 3]),
    Cubic([Point; 4]),
}

/// A vector.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Vector {
    x: f64,
    y: f64,
}

impl Vector {
    fn between(from: Point, to: Point) -> Self {
        Self {
            x: to.x - from.x,
            y: to.y - from.y,
        }
    }

    fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    fn is_zero(self) -> bool {
        self.x == 0.0 && self.y == 0.0
    }
}

impl Curve {
    /// The point at `t`, from 0 to 1.
    fn point(&self, t: f64) -> Point {
        let s = 1.0 - t;
        match *self {
            Self::Line([a, b]) => Point {
                x: a.x + t * (b.x - a.x),
                y: a.y + t * (b.y - a.y),
            },
            Self::Quad([a, b, c]) => {
                let (wa, wb, wc) = (s * s, 2.0 * s * t, t * t);
                Point {
                    x: wa * a.x + wb * b.x + wc * c.x,
                    y: wa * a.y + wb * b.y + wc * c.y,
                }
            }
            Self::Cubic([a, b, c, d]) => {
                let (wa, wb, wc, wd) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
                Point {
                    x: wa * a.x + wb * b.x + wc * c.x + wd * d.x,
                    y: wa * a.y + wb * b.y + wc * c.y + wd * d.y,
                }
            }
        }
    }

    /// The derivative at `t`.
    fn derivative(&self, t: f64) -> Vector {
        let s = 1.0 - t;
        match *self {
            Self::Line([a, b]) => Vector::between(a, b),
            Self::Quad([a, b, c]) => {
                let (ab, bc) = (Vector::between(a, b), Vector::between(b, c));
                Vector {
                    x: 2.0 * (s * ab.x + t * bc.x),
                    y: 2.0 * (s * ab.y + t * bc.y),
                }
            }
            Self::Cubic([a, b, c, d]) => {
                let (ab, bc, cd) = (
                    Vector::between(a, b),
                    Vector::between(b, c),
                    Vector::between(c, d),
                );
                let (wa, wb, wc) = (s * s, 2.0 * s * t, t * t);
                Vector {
                    x: 3.0 * (wa * ab.x + wb * bc.x + wc * cd.x),
                    y: 3.0 * (wa * ab.y + wb * bc.y + wc * cd.y),
                }
            }
        }
    }

    /// The direction at `t`: the derivative, or where it is zero the next
    /// derivative that is not, else the chord; `None` for a curve of one
    /// point.
    fn direction(&self, t: f64) -> Option<Vector> {
        let first = self.derivative(t);
        if !first.is_zero() {
            return Some(first);
        }
        let (second, third) = match *self {
            Self::Line(_) => (first, first),
            Self::Quad([a, b, c]) => (
                Vector {
                    x: a.x - 2.0 * b.x + c.x,
                    y: a.y - 2.0 * b.y + c.y,
                },
                first,
            ),
            Self::Cubic([a, b, c, d]) => {
                let s = 1.0 - t;
                let (abc, bcd) = (
                    Vector {
                        x: a.x - 2.0 * b.x + c.x,
                        y: a.y - 2.0 * b.y + c.y,
                    },
                    Vector {
                        x: b.x - 2.0 * c.x + d.x,
                        y: b.y - 2.0 * c.y + d.y,
                    },
                );
                (
                    Vector {
                        x: s * abc.x + t * bcd.x,
                        y: s * abc.y + t * bcd.y,
                    },
                    Vector {
                        x: bcd.x - abc.x,
                        y: bcd.y - abc.y,
                    },
                )
            }
        };
        let (start, end) = match *self {
            Self::Line([a, b]) => (a, b),
            Self::Quad([a, _, c]) => (a, c),
            Self::Cubic([a, _, _, d]) => (a, d),
        };
        [second, third, Vector::between(start, end)]
            .into_iter()
            .find(|vector| !vector.is_zero())
    }

    /// Its ends and, between them, every parameter where it turns along
    /// either axis, where that axis's derivative is zero, in order: where it
    /// stops and turns back, both are zero.
    fn turns(&self) -> Vec<f64> {
        let mut cuts = vec![0.0];
        match *self {
            Self::Line(_) => {}
            Self::Quad([a, b, c]) => cuts.extend(
                [
                    quadratic_extreme(a.x, b.x, c.x),
                    quadratic_extreme(a.y, b.y, c.y),
                ]
                .into_iter()
                .flatten(),
            ),
            Self::Cubic([a, b, c, d]) => cuts.extend(
                cubic_extremes(a.x, b.x, c.x, d.x)
                    .into_iter()
                    .chain(cubic_extremes(a.y, b.y, c.y, d.y))
                    .flatten(),
            ),
        }
        cuts.push(1.0);
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        cuts
    }

    /// The length from `from` to `to`, by the five-point Gauss-Legendre
    /// rule; a line's exactly.
    fn length(&self, from: f64, to: f64) -> f64 {
        if let Self::Line([a, b]) = *self {
            return Vector::between(a, b).length() * (to - from);
        }
        let half = (to - from) / 2.0;
        let middle = (from + to) / 2.0;
        let mut sum = 0.0;
        for (node, weight) in NODES.iter().zip(WEIGHTS) {
            sum += weight * self.derivative(middle + half * node).length();
        }
        sum * half
    }
}

/// A part of a curve whose length the rule gives to within its tolerance.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    /// The curve, in [`PathWalk::curves`].
    curve: usize,
    /// Where it starts and ends on the curve.
    from: f64,
    to: f64,
    /// The distance along the path at its start.
    start: f64,
    length: f64,
}

/// A path measured for walking along it (see the module documentation).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PathWalk {
    curves: Vec<Curve>,
    /// The pieces of every curve, in order, none without length.
    pieces: Vec<Piece>,
    length: f64,
}

/// A point on a path, and the direction the path runs in there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Tangent {
    pub(super) point: Point,
    /// A vector along the path, not of length 1.
    pub(super) x: f64,
    pub(super) y: f64,
}

impl PathWalk {
    /// The path of `commands`, measured.
    pub(super) fn new(commands: &[PathCommand]) -> Self {
        let origin = Point { x: 0.0, y: 0.0 };
        let (mut current, mut start) = (origin, origin);
        let mut curves = Vec::new();
        for command in commands {
            match *command {
                PathCommand::MoveTo(to) => {
                    current = to;
                    start = to;
                }
                PathCommand::LineTo(to) => {
                    curves.push(Curve::Line([current, to]));
                    current = to;
                }
                PathCommand::QuadTo(control, to) => {
                    curves.push(Curve::Quad([current, control, to]));
                    current = to;
                }
                PathCommand::CubicTo(first, second, to) => {
                    curves.push(Curve::Cubic([current, first, second, to]));
                    current = to;
                }
                PathCommand::Close => {
                    curves.push(Curve::Line([current, start]));
                    current = start;
                }
            }
        }
        let mut walk = Self {
            curves,
            pieces: Vec::new(),
            length: 0.0,
        };
        for index in 0..walk.curves.len() {
            let curve = walk.curves[index];
            for part in curve.turns().windows(2) {
                let whole = curve.length(part[0], part[1]);
                walk.cut(index, &curve, part[0], part[1], whole, 0);
            }
        }
        walk
    }

    /// Adds the part of `curve`, the curve `index`, from `from` to `to`,
    /// whose length by the rule is `whole`, as one piece, or as the pieces
    /// of its halves while they do not agree with it.
    fn cut(&mut self, index: usize, curve: &Curve, from: f64, to: f64, whole: f64, depth: u32) {
        if !(whole.is_finite() && whole > 0.0) {
            return;
        }
        let length = if matches!(curve, Curve::Line(_)) {
            whole
        } else {
            let middle = (from + to) / 2.0;
            let (left, right) = (curve.length(from, middle), curve.length(middle, to));
            let tolerance = (whole * 1e-12).max(1e-6);
            if depth < MAX_DEPTH && (left + right - whole).abs() > tolerance {
                self.cut(index, curve, from, middle, left, depth + 1);
                self.cut(index, curve, middle, to, right, depth + 1);
                return;
            }
            left + right
        };
        self.pieces.push(Piece {
            curve: index,
            from,
            to,
            start: self.length,
            length,
        });
        self.length += length;
    }

    /// The path's length, in its units: every subpath's.
    pub(super) fn length(&self) -> f64 {
        self.length
    }

    /// The point `distance` along the path, from 0 to its length, and its
    /// tangent; `None` past either end, or on a path without length.
    pub(super) fn at(&self, distance: f64) -> Option<Tangent> {
        if !(0.0..=self.length).contains(&distance) {
            return None;
        }
        let index = self
            .pieces
            .partition_point(|piece| piece.start + piece.length < distance)
            .min(self.pieces.len().checked_sub(1)?);
        let piece = self.pieces[index];
        let curve = &self.curves[piece.curve];
        let along = (distance - piece.start).clamp(0.0, piece.length);
        let t = match curve {
            Curve::Line(_) => piece.from + (piece.to - piece.from) * (along / piece.length),
            _ => solve(curve, &piece, along),
        };
        let direction = curve.direction(t)?;
        Some(Tangent {
            point: curve.point(t),
            x: direction.x,
            y: direction.y,
        })
    }
}

/// Where on `curve`, within `piece`, the length from the piece's start is
/// `along`: Newton's method on the rule's length, kept to a narrowing
/// bracket, which it halves where a step would leave it.
fn solve(curve: &Curve, piece: &Piece, along: f64) -> f64 {
    let (mut low, mut high) = (piece.from, piece.to);
    let mut t = piece.from + (piece.to - piece.from) * (along / piece.length);
    let tolerance = (piece.length * 1e-12).max(1e-7);
    for _ in 0..64 {
        let error = curve.length(piece.from, t) - along;
        if error.abs() <= tolerance {
            break;
        }
        if error > 0.0 {
            high = t;
        } else {
            low = t;
        }
        let speed = curve.derivative(t).length();
        let step = t - error / speed;
        t = if speed > 0.0 && step > low && step < high {
            step
        } else {
            (low + high) / 2.0
        };
        if high - low <= f64::EPSILON * high.abs().max(1.0) {
            break;
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::{Curve, PathWalk};
    use crate::scene::types::{PathCommand, Point};

    const KAPPA: f64 = 0.552_284_749_830_793_4;

    fn at(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// The circle of radius `r` about `(cx, cy)` as four cubic curves from its
    /// leftmost point, clockwise on the page, as the canvas's 4-curve circles
    /// run.
    fn circle(cx: f64, cy: f64, r: f64) -> Vec<PathCommand> {
        let k = KAPPA * r;
        vec![
            PathCommand::MoveTo(at(cx - r, cy)),
            PathCommand::CubicTo(at(cx - r, cy - k), at(cx - k, cy - r), at(cx, cy - r)),
            PathCommand::CubicTo(at(cx + k, cy - r), at(cx + r, cy - k), at(cx + r, cy)),
            PathCommand::CubicTo(at(cx + r, cy + k), at(cx + k, cy + r), at(cx, cy + r)),
            PathCommand::CubicTo(at(cx - k, cy + r), at(cx - r, cy + k), at(cx - r, cy)),
            PathCommand::Close,
        ]
    }

    /// The length of `curve` from the chords of 2^20 equal steps of its
    /// parameter: a flattening fine enough to be within a nanometre on these
    /// curves, which the walk does not use.
    fn chords(curve: &Curve) -> f64 {
        let steps = 1 << 20;
        let mut last = curve.point(0.0);
        let mut sum = 0.0;
        for step in 1..=steps {
            let next = curve.point(f64::from(step) / f64::from(steps));
            sum += ((next.x - last.x).powi(2) + (next.y - last.y).powi(2)).sqrt();
            last = next;
        }
        sum
    }

    #[test]
    fn lines_and_subpaths_add_their_lengths_and_a_move_adds_nothing() {
        let walk = PathWalk::new(&[
            PathCommand::MoveTo(at(10.0, 50.0)),
            PathCommand::LineTo(at(20.0, 50.0)),
            PathCommand::MoveTo(at(10.0, 70.0)),
            PathCommand::LineTo(at(40.0, 70.0)),
        ]);
        assert_eq!(walk.length(), 40.0);
        // Text runs on from the end of the first subpath to the start of the
        // second, as Chromium's `textPath` sets it.
        let tangent = walk.at(11.25).unwrap();
        assert_eq!(tangent.point, at(11.25, 70.0));
        assert_eq!((tangent.x, tangent.y), (30.0, 0.0));
        // Where they meet, the first's end.
        assert_eq!(walk.at(10.0).unwrap().point, at(20.0, 50.0));
        assert_eq!(walk.at(0.0).unwrap().point, at(10.0, 50.0));
        assert_eq!(walk.at(40.0).unwrap().point, at(40.0, 70.0));
        assert_eq!(walk.at(40.000_001), None);
        assert_eq!(walk.at(-0.000_001), None);
    }

    #[test]
    fn a_close_adds_the_line_back_to_its_subpath_s_start() {
        let walk = PathWalk::new(&[
            PathCommand::MoveTo(at(0.0, 0.0)),
            PathCommand::LineTo(at(30.0, 0.0)),
            PathCommand::LineTo(at(30.0, 40.0)),
            PathCommand::Close,
        ]);
        assert_eq!(walk.length(), 120.0);
        let tangent = walk.at(95.0).unwrap();
        assert_eq!(tangent.point, at(15.0, 20.0));
        assert_eq!((tangent.x, tangent.y), (-30.0, -40.0));
    }

    #[test]
    fn a_path_without_length_has_no_point() {
        for commands in [
            vec![PathCommand::MoveTo(at(5.0, 5.0))],
            vec![
                PathCommand::MoveTo(at(5.0, 5.0)),
                PathCommand::LineTo(at(5.0, 5.0)),
                PathCommand::CubicTo(at(5.0, 5.0), at(5.0, 5.0), at(5.0, 5.0)),
                PathCommand::Close,
            ],
            Vec::new(),
        ] {
            let walk = PathWalk::new(&commands);
            assert_eq!(walk.length(), 0.0);
            assert_eq!(walk.at(0.0), None);
        }
    }

    /// A command before any move starts at (0, 0), as `paint::path_box`
    /// reads it.
    #[test]
    fn a_path_without_a_first_move_starts_at_the_origin() {
        let walk = PathWalk::new(&[PathCommand::LineTo(at(3.0, 4.0))]);
        assert_eq!(walk.length(), 5.0);
        assert_eq!(walk.at(2.5).unwrap().point, at(1.5, 2.0));
    }

    /// The four-curve circle of radius 20 mm is 125,681.34 µm long (2π r is
    /// 125,663.71: the curves stray outside the circle by up to 0.027 % of
    /// its radius; Chromium 156 measures 125,681.5), within a nanometre of
    /// a flattening into 2^20 chords per curve; each point found lies on its
    /// curve, at the distance asked.
    #[test]
    fn curves_are_measured_along_the_curve() {
        let commands = circle(60_000.0, 60_000.0, 20_000.0);
        let walk = PathWalk::new(&commands);
        let reference: f64 = walk.curves.iter().map(chords).sum();
        assert!(
            (walk.length() - reference).abs() < 1e-3,
            "{} against {reference}",
            walk.length()
        );
        assert!(
            (walk.length() - 125_681.336).abs() < 0.001,
            "{}",
            walk.length()
        );
        // A quadratic and a cubic with a cusp-like end, against chords.
        for curve in [
            Curve::Quad([at(0.0, 40_000.0), at(20_000.0, 0.0), at(40_000.0, 40_000.0)]),
            Curve::Cubic([
                at(0.0, 0.0),
                at(0.0, 0.0),
                at(30_000.0, 10_000.0),
                at(10_000.0, -5_000.0),
            ]),
        ] {
            let (start, control, end) = match curve {
                Curve::Quad([a, b, c]) => (a, Some((b, b)), c),
                Curve::Cubic([a, b, c, d]) => (a, Some((b, c)), d),
                Curve::Line([a, b]) => (a, None, b),
            };
            let commands = match (curve, control) {
                (Curve::Quad(_), Some((b, _))) => {
                    vec![PathCommand::MoveTo(start), PathCommand::QuadTo(b, end)]
                }
                (_, Some((b, c))) => {
                    vec![PathCommand::MoveTo(start), PathCommand::CubicTo(b, c, end)]
                }
                _ => unreachable!(),
            };
            let walk = PathWalk::new(&commands);
            let reference = chords(&curve);
            assert!(
                (walk.length() - reference).abs() < 1e-3,
                "{} against {reference}",
                walk.length()
            );
            // Each point found lies at its distance from the start, measured
            // by chords up to its parameter.
            for step in 0..=20 {
                let distance = walk.length() * f64::from(step) / 20.0;
                let point = walk.at(distance).unwrap().point;
                let t = find(&curve, point);
                let near = curve.point(t);
                assert!((near.x - point.x).abs() < 1e-6 && (near.y - point.y).abs() < 1e-6);
                let partial = chords_to(&curve, t);
                assert!(
                    (partial - distance).abs() < 1e-3,
                    "{partial} against {distance}"
                );
            }
        }
        // On the circle, the tangent at each point is square to its radius,
        // within the four curves' own error, under a tenth of a degree.
        let walk = PathWalk::new(&commands);
        for step in 0..100 {
            let distance = walk.length() * f64::from(step) / 100.0;
            let tangent = walk.at(distance).unwrap();
            let (rx, ry) = (tangent.point.x - 60_000.0, tangent.point.y - 60_000.0);
            let cosine = (rx * tangent.x + ry * tangent.y)
                / ((rx * rx + ry * ry).sqrt() * (tangent.x.powi(2) + tangent.y.powi(2)).sqrt());
            assert!(cosine.abs() < 2e-3, "{cosine} at {distance}");
        }
    }

    /// The parameter of `curve` whose point is `point`, by bisection on the
    /// distance, for a curve that does not come back on itself.
    fn find(curve: &Curve, point: Point) -> f64 {
        let mut best = (f64::INFINITY, 0.0);
        let steps = 1 << 16;
        for step in 0..=steps {
            let t = f64::from(step) / f64::from(steps);
            let at = curve.point(t);
            let distance = (at.x - point.x).powi(2) + (at.y - point.y).powi(2);
            if distance < best.0 {
                best = (distance, t);
            }
        }
        let (mut low, mut high) = (
            (best.1 - 1.0 / f64::from(steps)).max(0.0),
            (best.1 + 1.0 / f64::from(steps)).min(1.0),
        );
        for _ in 0..80 {
            let a = low + (high - low) / 3.0;
            let b = high - (high - low) / 3.0;
            let da = (curve.point(a).x - point.x).powi(2) + (curve.point(a).y - point.y).powi(2);
            let db = (curve.point(b).x - point.x).powi(2) + (curve.point(b).y - point.y).powi(2);
            if da < db {
                high = b;
            } else {
                low = a;
            }
        }
        (low + high) / 2.0
    }

    /// The length of `curve` up to `t`, from 2^20 chords.
    fn chords_to(curve: &Curve, t: f64) -> f64 {
        let steps = 1 << 20;
        let mut last = curve.point(0.0);
        let mut sum = 0.0;
        for step in 1..=steps {
            let next = curve.point(t * f64::from(step) / f64::from(steps));
            sum += ((next.x - last.x).powi(2) + (next.y - last.y).powi(2)).sqrt();
            last = next;
        }
        sum
    }

    /// Where a curve's derivative is zero, its direction is the next
    /// derivative's: a cubic whose first control point lies on its start
    /// leaves towards its second.
    #[test]
    fn a_zero_derivative_takes_the_next_one_s_direction() {
        let curve = Curve::Cubic([at(0.0, 0.0), at(0.0, 0.0), at(10.0, 0.0), at(10.0, 10.0)]);
        let direction = curve.direction(0.0).unwrap();
        assert!(direction.x > 0.0 && direction.y == 0.0, "{direction:?}");
        let curve = Curve::Cubic([at(0.0, 0.0), at(0.0, 0.0), at(0.0, 0.0), at(0.0, 10.0)]);
        let direction = curve.direction(0.0).unwrap();
        assert!(direction.x == 0.0 && direction.y > 0.0, "{direction:?}");
        let point = Curve::Quad([at(1.0, 1.0), at(1.0, 1.0), at(1.0, 1.0)]);
        assert_eq!(point.direction(0.5), None);
        // A quadratic whose control point lies on its start leaves towards
        // its end; one that turns back on its line leaves its turn backwards.
        let curve = Curve::Quad([at(0.0, 0.0), at(0.0, 0.0), at(10.0, 5.0)]);
        assert_eq!(curve.derivative(0.0), super::Vector { x: 0.0, y: 0.0 });
        let direction = curve.direction(0.0).unwrap();
        assert!(
            direction.x > 0.0 && direction.y * 2.0 == direction.x,
            "{direction:?}"
        );
        let curve = Curve::Quad([at(0.0, 0.0), at(10.0, 0.0), at(0.0, 0.0)]);
        assert_eq!(curve.derivative(0.5), super::Vector { x: 0.0, y: 0.0 });
        let direction = curve.direction(0.5).unwrap();
        assert!(direction.x < 0.0 && direction.y == 0.0, "{direction:?}");
    }

    /// The walk of the one curve `curve`.
    fn walk_of(curve: Curve) -> PathWalk {
        let commands = match curve {
            Curve::Line([a, b]) => vec![PathCommand::MoveTo(a), PathCommand::LineTo(b)],
            Curve::Quad([a, b, c]) => vec![PathCommand::MoveTo(a), PathCommand::QuadTo(b, c)],
            Curve::Cubic([a, b, c, d]) => {
                vec![PathCommand::MoveTo(a), PathCommand::CubicTo(b, c, d)]
            }
        };
        PathWalk::new(&commands)
    }

    /// The length of `curve` from the chords of 2^16 equal steps of its
    /// parameter between each two of 0, `cuts` and 1, and of 2^15, taken
    /// on to no step at all (Richardson's extrapolation: the chords fall
    /// short by a multiple of the step's square), which the walk does not
    /// use.
    fn extrapolated(curve: &Curve, cuts: &[f64]) -> f64 {
        let mut ends = vec![0.0];
        ends.extend_from_slice(cuts);
        ends.push(1.0);
        let chords = |steps: u32| -> f64 {
            let mut sum = 0.0;
            for part in ends.windows(2) {
                let mut last = curve.point(part[0]);
                for step in 1..=steps {
                    let next = curve
                        .point(part[0] + (part[1] - part[0]) * f64::from(step) / f64::from(steps));
                    sum += ((next.x - last.x).powi(2) + (next.y - last.y).powi(2)).sqrt();
                    last = next;
                }
            }
            sum
        };
        let (coarse, fine) = (chords(1 << 15), chords(1 << 16));
        fine + (fine - coarse) / 3.0
    }

    /// A cubic that stops and turns back at a cusp is measured to the cusp
    /// and on from it, wherever on its parameter the cusp lies, not only at
    /// a half, a quarter or an eighth, where the pieces' own cuts would
    /// fall: within a picometre, its control points spanning 100 mm.
    #[test]
    fn a_cusp_anywhere_along_a_cubic_is_measured_to_it_and_on() {
        for step in 1..40 {
            let cusp = f64::from(step) / 40.0 + 0.003_7;
            // b - a is (1, 1) and c - b (-1, 0), and d - c is what makes the
            // derivative, (1-t)^2 (b-a) + 2t(1-t) (c-b) + t^2 (d-c), zero at
            // the cusp.
            let (p, q) = ((1.0 - cusp) * (1.0 - cusp), 2.0 * cusp * (1.0 - cusp));
            let (wx, wy) = ((q - p) / (cusp * cusp), -p / (cusp * cusp));
            let s = 100_000.0 / wx.abs().max((1.0 + wy).abs()).max(1.0);
            let curve = Curve::Cubic([at(0.0, 0.0), at(s, s), at(0.0, s), at(wx * s, s + wy * s)]);
            let length = walk_of(curve).length();
            let reference = extrapolated(&curve, &[cusp]);
            assert!(
                (length - reference).abs() < 1e-6,
                "a cusp at {cusp}: {length} against {reference}"
            );
        }
    }

    /// A cubic that runs along a line, turns back past its start and turns
    /// again is measured each way, and a point found on it lies at its
    /// distance, the tangent turning with it: along a level line, where x
    /// turns, and along an upright one, where x does not change and only y
    /// does, so only y's turns cut it.
    #[test]
    fn a_cubic_that_turns_back_on_its_line_is_measured_each_way() {
        let s = 100_000.0;
        // A point `u` along the line, and how far along the line a point is.
        let level = (
            (|u: f64| at(u, 0.0)) as fn(f64) -> Point,
            (|point: Point| point.x) as fn(Point) -> f64,
        );
        let upright = (
            (|u: f64| at(12_345.0, u)) as fn(f64) -> Point,
            (|point: Point| point.y) as fn(Point) -> f64,
        );
        for (on, along) in [level, upright] {
            let curve = Curve::Cubic([on(0.0), on(s), on(-s), on(0.5 * s)]);
            // The derivative along the line is zero at (6 -+ sqrt 10) / 13.
            let root = 10f64.sqrt();
            let (right, left) = (
                along(curve.point((6.0 - root) / 13.0)),
                along(curve.point((6.0 + root) / 13.0)),
            );
            let walk = walk_of(curve);
            let length = right + (right - left) + (0.5 * s - left);
            assert!(
                (walk.length() - length).abs() < 1e-6,
                "{} against {length}",
                walk.length()
            );
            for step in 0..=40 {
                let distance = walk.length() * (f64::from(step) / 40.0);
                let (u, forward) = if distance <= right {
                    (distance, true)
                } else if distance <= 2.0 * right - left {
                    (2.0 * right - distance, false)
                } else {
                    (left + distance - (2.0 * right - left), true)
                };
                let tangent = walk.at(distance).unwrap();
                let expected = on(u);
                assert!(
                    (tangent.point.x - expected.x).abs() < 1e-6
                        && (tangent.point.y - expected.y).abs() < 1e-6,
                    "{:?} against {expected:?} at {distance}",
                    tangent.point
                );
                let (ahead, across) = if along(at(1.0, 0.0)) == 1.0 {
                    (tangent.x, tangent.y)
                } else {
                    (tangent.y, tangent.x)
                };
                // At a turn, either way.
                if (distance - right).abs() > 1e-3 && (distance - (2.0 * right - left)).abs() > 1e-3
                {
                    assert_eq!(ahead > 0.0, forward, "{tangent:?} at {distance}");
                }
                assert_eq!(across, 0.0);
            }
        }
        // A quadratic that turns back on an upright line, wherever on its
        // parameter it turns: towards its control point, 100 mm up, and back
        // to its end, from 80 mm down to 90 mm up.
        for step in 0..18 {
            let end = s * (f64::from(step) / 10.0 - 0.8) + 137.0;
            let curve = Curve::Quad([at(500.0, 0.0), at(500.0, s), at(500.0, end)]);
            let farthest = curve.point(s / (2.0 * s - end)).y;
            let length = farthest + (farthest - end);
            let walk = walk_of(curve);
            assert!(
                (walk.length() - length).abs() < 1e-6,
                "to {end}: {} against {length}",
                walk.length()
            );
        }
    }

    /// A quadratic drawn as a cubic, whose derivative's square term is zero
    /// but for rounding, turns back where the quadratic does, along a
    /// slanted line.
    #[test]
    fn a_quadratic_drawn_as_a_cubic_turns_back_where_the_quadratic_does() {
        for (start, control, end) in [
            (0.0, 30_000.0, 7_500.0),
            (1_234.567, 98_765.432_1, 4_321.987),
            (-12_345.678, 33_333.333, -11_111.111),
        ] {
            let along = |u: f64| at(0.6 * u, 0.8 * u);
            let (first, second) = (
                start + 2.0 * (control - start) / 3.0,
                end + 2.0 * (control - end) / 3.0,
            );
            let curve = Curve::Cubic([along(start), along(first), along(second), along(end)]);
            let turn = (start - control) / (start - 2.0 * control + end);
            let farthest =
                start + 2.0 * turn * (1.0 - turn) * (control - start) + turn * turn * (end - start);
            let length = (farthest - start).abs() + (farthest - end).abs();
            let walk = walk_of(curve);
            assert!(
                (walk.length() - length).abs() < 1e-6,
                "{} against {length}",
                walk.length()
            );
        }
    }
}
