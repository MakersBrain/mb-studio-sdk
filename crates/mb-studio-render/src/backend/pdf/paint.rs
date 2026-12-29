// SPDX-License-Identifier: AGPL-3.0-or-later
//! The scene's paints as krilla's: colours, shadings and tiling patterns.

use krilla::color::rgb;
use krilla::geom::Transform as PdfTransform;
use krilla::num::NormalizedF32;
use krilla::paint::{
    Fill, FillRule as PdfFillRule, LinearGradient, Paint as PdfPaint, Pattern as PdfPattern,
    RadialGradient, SpreadMethod, Stop as PdfStop,
};
use krilla::surface::Surface;

use crate::scene::{Colour, Paint, Point, Spread, Stop, Tile};

use super::draw::path;

/// The most times a radial gradient that repeats or reflects lays its stops
/// out (see [`radial`]).
const MAX_RADIAL_REPEATS: u32 = 64;

/// One paint krilla fills or strokes with, at an opacity.
pub(super) struct Layer {
    pub(super) paint: PdfPaint,
    pub(super) opacity: NormalizedF32,
}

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

/// An alpha from 0 to 1.
fn normalized(value: f32) -> NormalizedF32 {
    NormalizedF32::new(value.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ONE)
}

/// A colour's alpha, of 255.
fn alpha(colour: &Colour) -> NormalizedF32 {
    normalized(f32::from(colour.rgba[3]) / 255.0)
}

/// A colour without its alpha: its spot, if any, is drawn in its colour
/// until story E4-26.
fn rgb(colour: &Colour) -> rgb::Color {
    let [red, green, blue, _] = colour.rgba;
    rgb::Color::new(red, green, blue)
}

/// A colour as a layer; none when it is transparent.
pub(super) fn solid(colour: &Colour) -> Option<Layer> {
    (colour.rgba[3] > 0).then(|| Layer {
        paint: rgb(colour).into(),
        opacity: alpha(colour),
    })
}

/// What `paint` fills or strokes `area` with, bottom first: one layer, but
/// for a pattern, its background and then its tile, and none for a
/// gradient without stops or a transparent colour.
pub(super) fn layers(surface: &mut Surface<'_>, paint: &Paint, area: Option<Area>) -> Vec<Layer> {
    match paint {
        Paint::Solid { colour } => solid(colour).into_iter().collect(),
        Paint::Axial {
            start,
            end,
            stops,
            spread,
        } => axial(*start, *end, stops, *spread).into_iter().collect(),
        Paint::Elliptical {
            centre,
            radius_x,
            radius_y,
            focus,
            stops,
            spread,
        } => {
            let ellipse = Ellipse {
                centre: *centre,
                radius_x: *radius_x,
                radius_y: *radius_y,
                focus: *focus,
            };
            radial(ellipse, stops, *spread, area).into_iter().collect()
        }
        Paint::Pattern {
            foreground,
            background,
            tile,
            ..
        } => {
            let mut layers: Vec<Layer> = solid(background).into_iter().collect();
            layers.extend(pattern(surface, foreground, tile));
            layers
        }
    }
}

/// krilla's stop of `stop`, at `offset` from 0 to 1.
fn stop(stop: &Stop, offset: f32) -> PdfStop {
    PdfStop {
        offset: normalized(offset),
        color: rgb(&stop.colour).into(),
        opacity: alpha(&stop.colour),
    }
}

/// The stops of a gradient that do not repeat.
fn stops(stops: &[Stop]) -> Vec<PdfStop> {
    stops
        .iter()
        .map(|each| stop(each, f32::from(each.offset) / 1000.0))
        .collect()
}

/// A gradient of no stops, one stop, or with ends that coincide: what it
/// paints instead of a shading, if it is one of those.
fn degenerate(stops: &[Stop], flat: bool) -> Option<Option<Layer>> {
    match stops {
        [] => Some(None),
        [only] => Some(solid(&only.colour)),
        [.., last] if flat => Some(solid(&last.colour)),
        _ => None,
    }
}

/// krilla's spread method.
fn spread_method(spread: Spread) -> SpreadMethod {
    match spread {
        Spread::Pad => SpreadMethod::Pad,
        Spread::Reflect => SpreadMethod::Reflect,
        Spread::Repeat => SpreadMethod::Repeat,
    }
}

/// A linear gradient from `start` to `end`.
#[allow(clippy::cast_possible_truncation)]
fn axial(start: Point, end: Point, gradient: &[Stop], spread: Spread) -> Option<Layer> {
    if let Some(layer) = degenerate(gradient, start == end) {
        return layer;
    }
    Some(Layer {
        paint: LinearGradient {
            x1: start.x as f32,
            y1: start.y as f32,
            x2: end.x as f32,
            y2: end.y as f32,
            transform: PdfTransform::identity(),
            spread_method: spread_method(spread),
            stops: stops(gradient),
            anti_alias: false,
        }
        .into(),
        opacity: NormalizedF32::ONE,
    })
}

/// A radial gradient's ellipse: the circle of radius 1 about the origin,
/// mapped by `x' = radius_x.x x + radius_y.x y + centre.x` and
/// `y' = radius_x.y x + radius_y.y y + centre.y`, and its focus on the page.
struct Ellipse {
    centre: Point,
    radius_x: Point,
    radius_y: Point,
    focus: Point,
}

impl Ellipse {
    /// The determinant of the map: 0 for a flat ellipse.
    fn determinant(&self) -> f64 {
        self.radius_x.x * self.radius_y.y - self.radius_y.x * self.radius_x.y
    }

    /// Whether the ellipse is flat, or too large to map back from.
    fn is_flat(&self) -> bool {
        let determinant = self.determinant();
        determinant == 0.0 || !determinant.is_finite()
    }

    /// A point of the page in the circle's coordinates.
    fn unit(&self, x: f64, y: f64) -> (f64, f64) {
        let determinant = self.determinant();
        let (dx, dy) = (x - self.centre.x, y - self.centre.y);
        (
            (self.radius_y.y * dx - self.radius_y.x * dy) / determinant,
            (self.radius_x.x * dy - self.radius_x.y * dx) / determinant,
        )
    }
}

/// How many times a radial gradient that repeats or reflects lays its
/// stops out to paint `area`: how far into the gradient its farthest corner
/// lies, at most [`MAX_RADIAL_REPEATS`], past which it pads, and the most
/// for a focus on or outside the circle. 1 for one that pads, or without an
/// area.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn repeats(ellipse: &Ellipse, spread: Spread, area: Option<Area>) -> u32 {
    let Some(area) = area.filter(|_| spread != Spread::Pad) else {
        return 1;
    };
    let (fx, fy) = ellipse.unit(ellipse.focus.x, ellipse.focus.y);
    let inside = 1.0 - libm::hypot(fx, fy);
    let farthest = [
        (area.left, area.top),
        (area.right, area.top),
        (area.left, area.bottom),
        (area.right, area.bottom),
    ]
    .into_iter()
    .map(|(x, y)| {
        let (u, v) = ellipse.unit(x, y);
        libm::hypot(u - fx, v - fy)
    })
    .fold(0.0_f64, f64::max);
    let reach = farthest / inside;
    if inside > 0.0 && reach.is_finite() {
        (reach.ceil().max(1.0) as u32).min(MAX_RADIAL_REPEATS)
    } else {
        MAX_RADIAL_REPEATS
    }
}

/// A radial gradient, from its focus, radius 0, to its outer circle,
/// radius 1, in the circle's coordinates mapped to the page.
///
/// PDF's radial shadings only pad, so a gradient that repeats or reflects
/// is laid out `n` times, from its focus to the circle `n` times as far,
/// with its stops `n` times over, each period reversed in turn where it
/// reflects; `n` is how far into the gradient the farthest corner of
/// `area` lies ([`repeats`]), at most [`MAX_RADIAL_REPEATS`]: past that the
/// gradient pads with its last stop. A point `p` lies at the gradient's `t`
/// where `|p - f - t (c - f)| = t`, so `t` is at most
/// `|p - f| / (1 - |c - f|)` for a focus `f` inside the circle about `c`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn radial(
    ellipse: Ellipse,
    gradient: &[Stop],
    spread: Spread,
    area: Option<Area>,
) -> Option<Layer> {
    if let Some(layer) = degenerate(gradient, ellipse.is_flat()) {
        return layer;
    }
    let (fx, fy) = ellipse.unit(ellipse.focus.x, ellipse.focus.y);
    let repeats = repeats(&ellipse, spread, area);
    let laid_out = if repeats == 1 {
        stops(gradient)
    } else {
        let mut laid_out = Vec::with_capacity(gradient.len() * repeats as usize);
        for period in 0..repeats {
            let reversed = spread == Spread::Reflect && period % 2 == 1;
            let mut push = |each: &Stop, offset: u16| {
                let at = (f64::from(period) + f64::from(offset) / 1000.0) / f64::from(repeats);
                laid_out.push(stop(each, at as f32));
            };
            if reversed {
                for each in gradient.iter().rev() {
                    push(each, 1000 - each.offset.min(1000));
                }
            } else {
                for each in gradient {
                    push(each, each.offset);
                }
            }
        }
        laid_out
    };
    let scale = f64::from(repeats);
    Some(Layer {
        paint: RadialGradient {
            fx: fx as f32,
            fy: fy as f32,
            fr: 0.0,
            cx: (fx * (1.0 - scale)) as f32,
            cy: (fy * (1.0 - scale)) as f32,
            cr: scale as f32,
            transform: PdfTransform::from_row(
                ellipse.radius_x.x as f32,
                ellipse.radius_x.y as f32,
                ellipse.radius_y.x as f32,
                ellipse.radius_y.y as f32,
                ellipse.centre.x as f32,
                ellipse.centre.y as f32,
            ),
            spread_method: SpreadMethod::Pad,
            stops: laid_out,
            anti_alias: false,
        }
        .into(),
        opacity: NormalizedF32::ONE,
    })
}

/// A pattern's tile as a tiling pattern: its marks filled in the foreground
/// colour, opaque, the pattern drawn at the colour's alpha; none for marks
/// that draw nothing or a transparent foreground.
#[allow(clippy::cast_possible_truncation)]
fn pattern(surface: &mut Surface<'_>, foreground: &Colour, tile: &Tile) -> Option<Layer> {
    let side = tile.size as f32;
    if foreground.rgba[3] == 0 || !(side > 0.0 && side.is_finite()) {
        return None;
    }
    let marks = path(&tile.marks)?;
    let mut builder = surface.stream_builder();
    let mut cell = builder.surface();
    cell.set_fill(Some(Fill {
        paint: rgb(foreground).into(),
        opacity: NormalizedF32::ONE,
        rule: PdfFillRule::NonZero,
    }));
    cell.set_stroke(None);
    cell.draw_path(&marks);
    cell.finish();
    let stream = builder.finish();
    Some(Layer {
        paint: PdfPattern {
            stream,
            transform: PdfTransform::from_translate(tile.origin.x as f32, tile.origin.y as f32),
            width: side,
            height: side,
        }
        .into(),
        opacity: alpha(foreground),
    })
}

#[cfg(test)]
mod tests {
    use super::{Area, Ellipse, MAX_RADIAL_REPEATS, repeats};
    use crate::scene::{Point, Spread};

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// A circle of radius 1,000 about (10,000, 10,000), stretched to 2,000
    /// across, its focus at `focus` in the circle's coordinates.
    fn ellipse(focus: (f64, f64)) -> Ellipse {
        Ellipse {
            centre: point(10_000.0, 10_000.0),
            radius_x: point(2_000.0, 0.0),
            radius_y: point(0.0, 1_000.0),
            focus: point(10_000.0 + 2_000.0 * focus.0, 10_000.0 + 1_000.0 * focus.1),
        }
    }

    fn area(left: f64, top: f64, right: f64, bottom: f64) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The periods reach the area's farthest corner from the focus, on each
    /// side of it, in the circle's coordinates: `ceil(|p - f| / (1 - |f|))`.
    #[test]
    fn a_radial_gradient_repeats_as_far_as_the_farthest_corner() {
        // The corners 1.5 and 4 radii across, 2 and 3 down, from the centre.
        let off_centre = area(7_000.0, 8_000.0, 18_000.0, 13_000.0);
        for (focus, expected) in [
            // |(4, 3) - 0| = 5.
            ((0.0, 0.0), 5),
            // |(-1.5, -2) - (0.5, 0)| = 2.83, |(4, 3) - (0.5, 0)| = 4.61,
            // over 0.5: 9.22.
            ((0.5, 0.0), 10),
            // |(4, 3) - (-0.5, 0)| = 5.41, over 0.5: 10.82.
            ((-0.5, 0.0), 11),
            // |(4, 3) - (0, 0.5)| = 4.72, over 0.5: 9.43.
            ((0.0, 0.5), 10),
            // |(4, 3) - (0, -0.5)| = 5.32, over 0.5: 10.63.
            ((0.0, -0.5), 11),
        ] {
            for spread in [Spread::Repeat, Spread::Reflect] {
                assert_eq!(
                    repeats(&ellipse(focus), spread, Some(off_centre)),
                    expected,
                    "{focus:?} {spread:?}"
                );
            }
        }
        // Each corner in turn the farthest: the area beside the centre on
        // each side, 3 radii across and 2 down, the focus at the centre.
        for (side, expected) in [
            (area(4_000.0, 8_000.0, 10_000.0, 12_000.0), 4),
            (area(10_000.0, 8_000.0, 18_000.0, 12_000.0), 5),
            (area(8_000.0, 6_000.0, 12_000.0, 10_000.0), 5),
            (area(8_000.0, 10_000.0, 12_000.0, 16_000.0), 7),
        ] {
            assert_eq!(
                repeats(&ellipse((0.0, 0.0)), Spread::Repeat, Some(side)),
                expected
            );
        }
        // Inside the first period: once.
        let inside = area(9_500.0, 9_800.0, 10_500.0, 10_200.0);
        assert_eq!(
            repeats(&ellipse((0.0, 0.0)), Spread::Repeat, Some(inside)),
            1
        );
    }

    /// Past 64 periods the gradient pads; a focus on or outside the circle
    /// takes the most; a gradient that pads, or has no area, is laid out
    /// once.
    #[test]
    fn a_radial_gradient_repeats_at_most_64_times() {
        let far = area(-1_000_000.0, -1_000_000.0, 1_000_000.0, 1_000_000.0);
        assert_eq!(
            repeats(&ellipse((0.0, 0.0)), Spread::Repeat, Some(far)),
            MAX_RADIAL_REPEATS
        );
        let near = area(9_000.0, 9_000.0, 11_000.0, 11_000.0);
        for focus in [(1.0, 0.0), (0.0, -1.5)] {
            assert_eq!(
                repeats(&ellipse(focus), Spread::Reflect, Some(near)),
                MAX_RADIAL_REPEATS,
                "{focus:?}"
            );
        }
        assert_eq!(repeats(&ellipse((0.0, 0.0)), Spread::Pad, Some(far)), 1);
        assert_eq!(repeats(&ellipse((0.0, 0.0)), Spread::Repeat, None), 1);
    }

    /// A point's coordinates in the circle undo the map from the circle to
    /// the page, for an ellipse turned and sheared.
    #[test]
    fn the_circle_s_coordinates_undo_the_map() {
        let ellipse = Ellipse {
            centre: point(10_000.0, 20_000.0),
            radius_x: point(2_000.0, 500.0),
            radius_y: point(-700.0, 1_500.0),
            focus: point(10_000.0, 20_000.0),
        };
        for (u, v) in [
            (0.0, 0.0),
            (1.0, 0.0),
            (0.0, 1.0),
            (-2.5, 0.75),
            (3.0, -4.0),
        ] {
            let x = ellipse.centre.x + u * ellipse.radius_x.x + v * ellipse.radius_y.x;
            let y = ellipse.centre.y + u * ellipse.radius_x.y + v * ellipse.radius_y.y;
            let (back_u, back_v) = ellipse.unit(x, y);
            assert!(
                (back_u - u).abs() < 1e-12 && (back_v - v).abs() < 1e-12,
                "({u}, {v})"
            );
        }
    }

    /// An ellipse is flat when its map cannot be undone: its determinant 0,
    /// or too large to hold.
    #[test]
    fn a_flat_or_endless_ellipse_is_flat() {
        let mut flat = ellipse((0.0, 0.0));
        assert!(!flat.is_flat());
        flat.radius_y = point(4_000.0, 0.0);
        assert!(flat.is_flat());
        let mut endless = ellipse((0.0, 0.0));
        endless.radius_x = point(1e200, 0.0);
        endless.radius_y = point(0.0, 1e200);
        assert!(endless.is_flat());
    }
}
