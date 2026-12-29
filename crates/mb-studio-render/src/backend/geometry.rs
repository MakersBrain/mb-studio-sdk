// SPDX-License-Identifier: AGPL-3.0-or-later
//! The geometry the backends share (stories E4-23 and E4-29), so that the
//! PDF and the SVG backends draw the same things from the same numbers: the
//! box a path's points span, the grid bitmap text lies on and its bands of
//! rows, and a radial gradient's ellipse.

use std::collections::BTreeMap;

use crate::scene::{DotRect, PathCommand, Point};

/// The box, in the coordinates of the item painted, that a paint covers: of
/// the points of its path, its control points included, and for an outline,
/// grown by its width.
#[derive(Debug, Clone, Copy)]
pub(super) struct Area {
    pub(super) left: f64,
    pub(super) top: f64,
    pub(super) right: f64,
    pub(super) bottom: f64,
}

/// The box of every point of `commands`, their control points included.
pub(super) fn commands_area(commands: &[PathCommand]) -> Option<Area> {
    let mut area: Option<Area> = None;
    let mut add = |point: Point| {
        let grown = area.get_or_insert(Area {
            left: point.x,
            top: point.y,
            right: point.x,
            bottom: point.y,
        });
        grown.left = grown.left.min(point.x);
        grown.top = grown.top.min(point.y);
        grown.right = grown.right.max(point.x);
        grown.bottom = grown.bottom.max(point.y);
    };
    for command in commands {
        match *command {
            PathCommand::MoveTo(to) | PathCommand::LineTo(to) => add(to),
            PathCommand::QuadTo(control, to) => {
                add(control);
                add(to);
            }
            PathCommand::CubicTo(first, second, to) => {
                add(first);
                add(second);
                add(to);
            }
            PathCommand::Close => {}
        }
    }
    area
}

/// The pitch of the grid bitmap text of dot `dot` lies on, in micrometres:
/// that of the dpi it was laid out at. `dot` is that pitch rounded to a
/// thousandth of a micrometre, which over a page would draw the grid a
/// fraction of a dot away from that dpi's pixels: at 600 dpi, past the PDF
/// backend's inset within 4 cm. A dot that is no dpi's, a barcode's own, is
/// its own pitch.
pub(super) fn bitmap_pitch(dot: f64) -> f64 {
    let dpi = (25_400.0 / dot).round();
    if dpi >= 1.0 && (25_400.0 / dpi - dot).abs() <= 0.0005 {
        25_400.0 / dpi
    } else {
        dot
    }
}

/// Rows of dots `top` to `bottom` that light the same `runs`: each a left
/// and a right edge in dots, in order, apart.
#[derive(Debug, PartialEq)]
pub(super) struct Band {
    pub(super) top: i64,
    pub(super) bottom: i64,
    pub(super) runs: Vec<(i64, i64)>,
}

/// The dots `rectangles` light, which may overlap, as bands of rows in
/// order.
pub(super) fn bands(rectangles: &[DotRect]) -> Vec<Band> {
    let mut rows: BTreeMap<i64, Vec<(i64, i64)>> = BTreeMap::new();
    for rect in rectangles {
        let right = rect.x.saturating_add(rect.width);
        for row in rect.y..rect.y.saturating_add(rect.height) {
            rows.entry(row).or_default().push((rect.x, right));
        }
    }
    let mut bands: Vec<Band> = Vec::new();
    for (row, mut spans) in rows {
        spans.sort_unstable();
        let mut runs: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
        for (left, right) in spans {
            match runs.last_mut() {
                Some(last) if left <= last.1 => last.1 = last.1.max(right),
                _ => runs.push((left, right)),
            }
        }
        match bands.last_mut() {
            Some(band) if band.bottom == row && band.runs == runs => band.bottom = row + 1,
            _ => bands.push(Band {
                top: row,
                bottom: row + 1,
                runs,
            }),
        }
    }
    bands
}

/// A radial gradient's ellipse: the circle of radius 1 about the origin,
/// mapped by `x' = radius_x.x x + radius_y.x y + centre.x` and
/// `y' = radius_x.y x + radius_y.y y + centre.y`, and its focus on the page.
pub(super) struct Ellipse {
    pub(super) centre: Point,
    pub(super) radius_x: Point,
    pub(super) radius_y: Point,
    pub(super) focus: Point,
}

impl Ellipse {
    /// The determinant of the map: 0 for a flat ellipse.
    fn determinant(&self) -> f64 {
        self.radius_x.x * self.radius_y.y - self.radius_y.x * self.radius_x.y
    }

    /// Whether the ellipse is flat, or too large to map back from.
    pub(super) fn is_flat(&self) -> bool {
        let determinant = self.determinant();
        determinant == 0.0 || !determinant.is_finite()
    }

    /// A point of the page in the circle's coordinates.
    pub(super) fn unit(&self, x: f64, y: f64) -> (f64, f64) {
        let determinant = self.determinant();
        let (dx, dy) = (x - self.centre.x, y - self.centre.y);
        (
            (self.radius_y.y * dx - self.radius_y.x * dy) / determinant,
            (self.radius_x.x * dy - self.radius_x.y * dx) / determinant,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Band, bands, commands_area};
    use crate::scene::{DotRect, PathCommand, Point};

    #[test]
    fn overlapping_dots_merge_into_bands_of_rows() {
        let rect = |x, y, width, height| DotRect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(
            bands(&[
                rect(0, 0, 2, 2),
                rect(1, 0, 3, 2),
                rect(6, 1, 1, 1),
                rect(0, 2, 4, 1)
            ]),
            [
                Band {
                    top: 0,
                    bottom: 1,
                    runs: vec![(0, 4)]
                },
                Band {
                    top: 1,
                    bottom: 2,
                    runs: vec![(0, 4), (6, 7)]
                },
                Band {
                    top: 2,
                    bottom: 3,
                    runs: vec![(0, 4)]
                },
            ]
        );
    }

    #[test]
    fn a_path_s_area_holds_its_control_points() {
        let at = |x, y| Point { x, y };
        let area = commands_area(&[
            PathCommand::MoveTo(at(1.0, 2.0)),
            PathCommand::QuadTo(at(-3.0, 5.0), at(4.0, 2.0)),
            PathCommand::CubicTo(at(4.0, -6.0), at(2.0, 9.0), at(1.0, 2.0)),
            PathCommand::Close,
        ])
        .unwrap();
        assert_eq!(
            (area.left, area.top, area.right, area.bottom),
            (-3.0, -6.0, 4.0, 9.0)
        );
        assert!(commands_area(&[PathCommand::Close]).is_none());
    }
}
