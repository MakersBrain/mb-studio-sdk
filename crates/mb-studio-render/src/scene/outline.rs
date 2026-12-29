// SPDX-License-Identifier: AGPL-3.0-or-later
//! The path a backend fills and strokes a shape along (story E4-05), so that
//! the raster, the PDF and the SVG backends draw every kind as mb-studio's
//! canvas draws it (`ui/canvas/element-style.ts` and `ElementLayer.svelte`),
//! from one function.

#[cfg(doc)]
use super::types::{DEFAULT_MITER_LIMIT, Stroke};
use super::types::{FillRule, Geometry, PathCommand, Point, Rect, Shape};

/// How far along its tangent a cubic curve's control point lies from each
/// end of a quarter of an ellipse, as a fraction of the radius: 4/3 times
/// (√2 - 1), which strays from the ellipse by less than 0.03 % of its radius.
const KAPPA: f64 = 0.552_284_749_830_793_4;

impl Shape {
    /// The path the shape's fill covers and its outline is centred on, in
    /// micrometres in its group's coordinates, as the canvas draws the kind:
    ///
    /// - **A rectangle**: its box inset by half its outline's width on every
    ///   side, as the canvas's `insetOutline` places it, with the corner
    ///   radius of its [`Geometry::Rect`] (already at most half the shorter
    ///   side of the box) at most half the inset width across and half the
    ///   inset height down, as SVG draws a `rect`'s `rx`. It runs as SVG's
    ///   `rect` does, which a dashed outline starts from: from the left end
    ///   of the top edge, clockwise on the page, each rounded corner a cubic
    ///   curve, then closed.
    /// - **An ellipse**: the ellipse inscribed in the box inset the same way,
    ///   as four cubic curves from its rightmost point, clockwise, as SVG's
    ///   `ellipse` runs.
    /// - **A triangle**: its apex at the top centre of the box, then the
    ///   bottom right and bottom left corners, closed; its outline is
    ///   centred on its edges.
    /// - **A line**: from its start to its end, open.
    /// - **A polygon**: its corners in order, closed.
    /// - **A path**: its commands.
    /// - **The modules of a code** (story E4-08), which are only filled: for
    ///   each row, top first, each run of dark cells, left first, as a
    ///   rectangle from its top-left corner, clockwise, closed. Runs that
    ///   meet share their edges exactly, so the nonzero fill covers the dark
    ///   cells with no seam between them.
    ///
    /// The fill and the outline share the path, as the canvas's SVG drawing
    /// does: under a translucent outline, the fill shows inside the path and
    /// not outside it. A backend strokes it with the [`Stroke`]'s width,
    /// dashes, cap, join and [`Stroke::miter_limit`], which for every shape
    /// of the document is [`DEFAULT_MITER_LIMIT`], SVG's 4, as the canvas
    /// strokes it, and only a placed SVG sets otherwise. Empty, so nothing is drawn, for a rectangle or an
    /// ellipse whose outline is as wide as its box or its height, or wider:
    /// its inset box has no width or no height, and the canvas draws no
    /// `rect` or `ellipse` without one.
    #[must_use]
    pub fn outline(&self) -> Vec<PathCommand> {
        let width = self.stroke.as_ref().map_or(0.0, |stroke| stroke.width);
        match &self.geometry {
            Geometry::Rect { radius } => match inset(self.bounds, width) {
                Some(inner) => rectangle(inner, *radius),
                None => Vec::new(),
            },
            Geometry::Ellipse => match inset(self.bounds, width) {
                Some(inner) => ellipse(inner),
                None => Vec::new(),
            },
            Geometry::Triangle => {
                let Rect {
                    x,
                    y,
                    width,
                    height,
                } = self.bounds;
                vec![
                    PathCommand::MoveTo(Point {
                        x: x + width / 2.0,
                        y,
                    }),
                    PathCommand::LineTo(Point {
                        x: x + width,
                        y: y + height,
                    }),
                    PathCommand::LineTo(Point { x, y: y + height }),
                    PathCommand::Close,
                ]
            }
            Geometry::Line { from, to } => {
                vec![PathCommand::MoveTo(*from), PathCommand::LineTo(*to)]
            }
            Geometry::Polygon { points } => match points.split_first() {
                Some((first, rest)) => std::iter::once(PathCommand::MoveTo(*first))
                    .chain(rest.iter().map(|point| PathCommand::LineTo(*point)))
                    .chain(std::iter::once(PathCommand::Close))
                    .collect(),
                None => Vec::new(),
            },
            Geometry::Path { commands, .. } => commands.clone(),
            Geometry::Modules {
                columns,
                rows,
                dark,
            } => modules(columns, rows, dark),
        }
    }

    /// Which points [`outline`](Self::outline) fills: a path's own rule,
    /// and for every other kind nonzero, SVG's default, which the canvas
    /// fills them with.
    #[must_use]
    pub fn fill_rule(&self) -> FillRule {
        match &self.geometry {
            Geometry::Path { fill_rule, .. } => *fill_rule,
            _ => FillRule::Nonzero,
        }
    }
}

/// `bounds` inset by half of `width` on every side; `None` when that leaves
/// no width or no height.
fn inset(bounds: Rect, width: f64) -> Option<Rect> {
    let inner = Rect {
        x: bounds.x + width / 2.0,
        y: bounds.y + width / 2.0,
        width: bounds.width - width,
        height: bounds.height - width,
    };
    (inner.width > 0.0 && inner.height > 0.0).then_some(inner)
}

/// The path of SVG's `rect` in `inner` with corners of `radius`, which SVG
/// reduces to half the width across and half the height down.
fn rectangle(inner: Rect, radius: f64) -> Vec<PathCommand> {
    let Rect {
        x,
        y,
        width,
        height,
    } = inner;
    let (right, bottom) = (x + width, y + height);
    let rx = radius.min(width / 2.0).max(0.0);
    let ry = radius.min(height / 2.0).max(0.0);
    let at = |x: f64, y: f64| Point { x, y };
    if rx == 0.0 || ry == 0.0 {
        return vec![
            PathCommand::MoveTo(at(x, y)),
            PathCommand::LineTo(at(right, y)),
            PathCommand::LineTo(at(right, bottom)),
            PathCommand::LineTo(at(x, bottom)),
            PathCommand::Close,
        ];
    }
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    vec![
        PathCommand::MoveTo(at(x + rx, y)),
        PathCommand::LineTo(at(right - rx, y)),
        PathCommand::CubicTo(
            at(right - rx + kx, y),
            at(right, y + ry - ky),
            at(right, y + ry),
        ),
        PathCommand::LineTo(at(right, bottom - ry)),
        PathCommand::CubicTo(
            at(right, bottom - ry + ky),
            at(right - rx + kx, bottom),
            at(right - rx, bottom),
        ),
        PathCommand::LineTo(at(x + rx, bottom)),
        PathCommand::CubicTo(
            at(x + rx - kx, bottom),
            at(x, bottom - ry + ky),
            at(x, bottom - ry),
        ),
        PathCommand::LineTo(at(x, y + ry)),
        PathCommand::CubicTo(at(x, y + ry - ky), at(x + rx - kx, y), at(x + rx, y)),
        PathCommand::Close,
    ]
}

/// The path of SVG's `ellipse` inscribed in `inner`: four cubic curves from
/// its rightmost point, clockwise on the page.
fn ellipse(inner: Rect) -> Vec<PathCommand> {
    let Point { x: cx, y: cy } = inner.centre();
    let (rx, ry) = (inner.width / 2.0, inner.height / 2.0);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    let at = |x: f64, y: f64| Point { x, y };
    vec![
        PathCommand::MoveTo(at(cx + rx, cy)),
        PathCommand::CubicTo(at(cx + rx, cy + ky), at(cx + kx, cy + ry), at(cx, cy + ry)),
        PathCommand::CubicTo(at(cx - kx, cy + ry), at(cx - rx, cy + ky), at(cx - rx, cy)),
        PathCommand::CubicTo(at(cx - rx, cy - ky), at(cx - kx, cy - ry), at(cx, cy - ry)),
        PathCommand::CubicTo(at(cx + kx, cy - ry), at(cx + rx, cy - ky), at(cx + rx, cy)),
        PathCommand::Close,
    ]
}

/// The dark cells of a code's modules as rectangles, one for each run of
/// dark cells in a row. A row or a column past the edges given is left out.
fn modules(columns: &[f64], rows: &[f64], dark: &[String]) -> Vec<PathCommand> {
    let at = |x: f64, y: f64| Point { x, y };
    let mut path = Vec::new();
    for (row, cells) in dark.iter().enumerate() {
        let (Some(&top), Some(&bottom)) = (rows.get(row), rows.get(row + 1)) else {
            break;
        };
        let cells = cells.as_bytes();
        let mut column = 0;
        while column < cells.len() {
            if cells[column] != b'1' {
                column += 1;
                continue;
            }
            let start = column;
            while column < cells.len() && cells[column] == b'1' {
                column += 1;
            }
            let (Some(&left), Some(&right)) = (columns.get(start), columns.get(column)) else {
                break;
            };
            path.extend([
                PathCommand::MoveTo(at(left, top)),
                PathCommand::LineTo(at(right, top)),
                PathCommand::LineTo(at(right, bottom)),
                PathCommand::LineTo(at(left, bottom)),
                PathCommand::Close,
            ]);
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use super::{KAPPA, modules};
    use crate::scene::{PathCommand, Point};

    #[test]
    fn kappa_is_four_thirds_of_root_two_less_one() {
        assert!((KAPPA - 4.0 / 3.0 * (2f64.sqrt() - 1.0)).abs() < 1e-15);
    }

    #[test]
    fn the_modules_are_a_rectangle_for_each_run_of_dark_cells() {
        let path = modules(
            &[0.0, 10.0, 20.0, 30.0],
            &[0.0, 10.0, 20.0],
            &["110".to_owned(), "101".to_owned()],
        );
        let rectangle = |left: f64, top: f64, right: f64, bottom: f64| {
            [
                PathCommand::MoveTo(Point { x: left, y: top }),
                PathCommand::LineTo(Point { x: right, y: top }),
                PathCommand::LineTo(Point {
                    x: right,
                    y: bottom,
                }),
                PathCommand::LineTo(Point { x: left, y: bottom }),
                PathCommand::Close,
            ]
        };
        let expected: Vec<PathCommand> = [
            rectangle(0.0, 0.0, 20.0, 10.0),
            rectangle(0.0, 10.0, 10.0, 20.0),
            rectangle(20.0, 10.0, 30.0, 20.0),
        ]
        .concat();
        assert_eq!(path, expected);
        // Edges past those given leave the rest out.
        assert_eq!(modules(&[0.0, 10.0], &[0.0, 10.0], &["11".to_owned()]), []);
    }
}
