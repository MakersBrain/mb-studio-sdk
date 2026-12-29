// SPDX-License-Identifier: AGPL-3.0-or-later
//! The scene's paints as SVG paints: colours, and gradients and patterns as
//! paint servers in `userSpaceOnUse` units.

use std::fmt::Write as _;

use crate::scene::{Colour, Paint, Point, Spread, Stop, Tile};

use super::write::Writer;
use super::xml::{mm, path_data, ratio};

/// How many parts the span between two stops whose colours and alphas both
/// differ is cut into (see [`stops`]): mb-studio's `STRAIGHT_ALPHA_PARTS`
/// (`core/paint-layout.ts`, story E4-50).
const STRAIGHT_ALPHA_PARTS: u16 = 8;

/// What an area is painted with in the SVG.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum SvgPaint {
    /// Nothing: a transparent colour, or a gradient without stops.
    None,
    /// A colour, or a paint server's `url(#id)`, and the opacity it is drawn
    /// at, from 0 to 1, when it is less than 1.
    Value { value: String, opacity: Option<f64> },
}

impl SvgPaint {
    /// The paint as the attributes `name` and `name-opacity`, such as
    /// ` fill="#ff0000" fill-opacity="0.5"`, or ` fill="none"`.
    pub(super) fn attributes(&self, name: &str) -> String {
        match self {
            Self::None => format!(" {name}=\"none\""),
            Self::Value { value, opacity } => {
                let mut out = format!(" {name}=\"{value}\"");
                if let Some(opacity) = opacity {
                    let _ = write!(out, " {name}-opacity=\"{}\"", ratio(*opacity));
                }
                out
            }
        }
    }

    /// Whether the paint draws anything.
    pub(super) fn draws(&self) -> bool {
        !matches!(self, Self::None)
    }
}

/// A colour's red, green and blue as SVG writes them: `black` for black, as
/// mb-studio's export writes a code's colour, which its import reads back
/// (`formats/imports.ts`), and `#rrggbb` for every other.
fn rgb(colour: [u8; 4]) -> String {
    let [red, green, blue, _] = colour;
    if [red, green, blue] == [0, 0, 0] {
        "black".to_owned()
    } else {
        format!("#{red:02x}{green:02x}{blue:02x}")
    }
}

/// An alpha of 255 as an opacity, `None` when opaque.
fn opacity(alpha: u8) -> Option<f64> {
    (alpha < 255).then(|| f64::from(alpha) / 255.0)
}

/// A colour as a paint; nothing when it is transparent. A spot colour is
/// drawn in its colour, its swatch's, as a process colour.
pub(super) fn solid(colour: &Colour) -> SvgPaint {
    if colour.rgba[3] == 0 {
        return SvgPaint::None;
    }
    SvgPaint::Value {
        value: rgb(colour.rgba),
        opacity: opacity(colour.rgba[3]),
    }
}

/// A gradient of no stops, one stop, or one whose ends coincide or whose
/// ellipse is flat: what it paints instead of a gradient, if it is one of
/// those, as SVG and the PDF backend paint it.
fn degenerate(stops: &[Stop], flat: bool) -> Option<SvgPaint> {
    match stops {
        [] => Some(SvgPaint::None),
        [only] => Some(solid(&only.colour)),
        [.., last] if flat => Some(solid(&last.colour)),
        _ => None,
    }
}

/// SVG's `spreadMethod`.
fn spread_method(spread: Spread) -> &'static str {
    match spread {
        Spread::Pad => "pad",
        Spread::Reflect => "reflect",
        Spread::Repeat => "repeat",
    }
}

/// The `<stop>`s of a gradient, mixed with straight alpha whatever the
/// renderer: SVG gradients mix straight in Chromium and resvg, as the scene
/// and the other backends mix them, but a renderer that mixes them
/// premultiplied would darken the span between two stops whose colours and
/// alphas both differ, so each such span is cut into
/// [`STRAIGHT_ALPHA_PARTS`] parts by stops of the colour and the alpha that
/// straight mixing gives there, as mb-studio's export writes them
/// (`svgStops`, story E4-50). A hard edge, two stops at one offset, is left
/// as it is.
fn stops(out: &mut String, stops: &[Stop]) {
    let mut push = |offset: f64, rgba: [f64; 4]| {
        let colour = rgba.map(|channel| channel.round().clamp(0.0, 255.0) as u8);
        let _ = write!(
            out,
            "<stop offset=\"{}\" stop-color=\"{}\"",
            ratio(offset / 1000.0),
            rgb(colour)
        );
        if rgba[3] < 255.0 {
            let _ = write!(out, " stop-opacity=\"{}\"", ratio(rgba[3].max(0.0) / 255.0));
        }
        out.push_str("/>");
    };
    for (index, stop) in stops.iter().enumerate() {
        let here = stop.colour.rgba.map(f64::from);
        if let Some(before) = index.checked_sub(1).map(|before| &stops[before]) {
            let from = before.colour.rgba.map(f64::from);
            let colour_differs = (0..3).any(|channel| from[channel] != here[channel]);
            if before.offset < stop.offset && colour_differs && from[3] != here[3] {
                for part in 1..STRAIGHT_ALPHA_PARTS {
                    let t = f64::from(part) / f64::from(STRAIGHT_ALPHA_PARTS);
                    let offset = f64::from(before.offset)
                        + (f64::from(stop.offset) - f64::from(before.offset)) * t;
                    let mixed = std::array::from_fn(|channel| {
                        from[channel] + (here[channel] - from[channel]) * t
                    });
                    push(offset, mixed);
                }
            }
        }
        push(f64::from(stop.offset), here);
    }
}

impl Writer<'_, '_> {
    /// `paint` as an SVG paint, defining the gradient or pattern it uses.
    pub(super) fn paint(&mut self, paint: &Paint) -> SvgPaint {
        match paint {
            Paint::Solid { colour } => solid(colour),
            Paint::Axial {
                start,
                end,
                stops: gradient,
                spread,
            } => self.linear(*start, *end, gradient, *spread),
            Paint::Elliptical {
                centre,
                radius_x,
                radius_y,
                focus,
                stops: gradient,
                spread,
            } => self.radial(
                Ellipse {
                    centre: *centre,
                    radius_x: *radius_x,
                    radius_y: *radius_y,
                    focus: *focus,
                },
                gradient,
                *spread,
            ),
            Paint::Pattern {
                foreground,
                background,
                tile,
                ..
            } => self.pattern(foreground, background, tile),
        }
    }

    /// A linear gradient from `start` to `end`, the scene's points, in the
    /// user space of the item it paints (decision 18 of the E4 stories).
    fn linear(&mut self, start: Point, end: Point, gradient: &[Stop], spread: Spread) -> SvgPaint {
        if let Some(paint) = degenerate(gradient, start == end) {
            return paint;
        }
        let id = self.id('g');
        let _ = write!(
            self.defs,
            "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" \
             x2=\"{}\" y2=\"{}\"",
            mm(start.x),
            mm(start.y),
            mm(end.x),
            mm(end.y)
        );
        if spread != Spread::Pad {
            let _ = write!(self.defs, " spreadMethod=\"{}\"", spread_method(spread));
        }
        self.defs.push('>');
        stops(&mut self.defs, gradient);
        self.defs.push_str("</linearGradient>");
        server(&id)
    }

    /// A radial gradient from its focus to its outer ellipse, in the user
    /// space of the item it paints: a circle, as the document's radial
    /// gradients are, by its centre, radius and focus on the page; any other
    /// ellipse, as a placed SVG may give, as the circle of radius 1 about
    /// the origin with its focus, mapped to the page by its
    /// `gradientTransform`.
    fn radial(&mut self, ellipse: Ellipse, gradient: &[Stop], spread: Spread) -> SvgPaint {
        let determinant = ellipse.determinant();
        let flat = determinant == 0.0 || !determinant.is_finite();
        if let Some(paint) = degenerate(gradient, flat) {
            return paint;
        }
        let id = self.id('g');
        let Ellipse {
            centre,
            radius_x,
            radius_y,
            focus,
        } = ellipse;
        let _ = write!(
            self.defs,
            "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\""
        );
        match ellipse.circle() {
            Some(radius) => {
                let _ = write!(
                    self.defs,
                    " cx=\"{}\" cy=\"{}\" r=\"{}\"",
                    mm(centre.x),
                    mm(centre.y),
                    mm(radius)
                );
                if focus != centre {
                    let _ = write!(self.defs, " fx=\"{}\" fy=\"{}\"", mm(focus.x), mm(focus.y));
                }
            }
            None => {
                let (fx, fy) = ellipse.unit(focus);
                self.defs.push_str(" cx=\"0\" cy=\"0\" r=\"1\"");
                if (fx, fy) != (0.0, 0.0) {
                    let _ = write!(self.defs, " fx=\"{}\" fy=\"{}\"", ratio(fx), ratio(fy));
                }
                let _ = write!(
                    self.defs,
                    " gradientTransform=\"matrix({} {} {} {} {} {})\"",
                    mm(radius_x.x),
                    mm(radius_x.y),
                    mm(radius_y.x),
                    mm(radius_y.y),
                    mm(centre.x),
                    mm(centre.y)
                );
            }
        }
        if spread != Spread::Pad {
            let _ = write!(self.defs, " spreadMethod=\"{}\"", spread_method(spread));
        }
        self.defs.push('>');
        stops(&mut self.defs, gradient);
        self.defs.push_str("</radialGradient>");
        server(&id)
    }

    /// A pattern: its tile, in the user space of the item it paints, its
    /// background filling the tile and its marks over it in its foreground,
    /// each tile clipped to itself. A tile without a side is its background
    /// alone, as the PDF backend draws it.
    fn pattern(&mut self, foreground: &Colour, background: &Colour, tile: &Tile) -> SvgPaint {
        let marks = path_data(&tile.marks);
        let side = tile.size;
        let foreground = solid(foreground);
        let background = solid(background);
        if !(side > 0.0 && side.is_finite()) || !foreground.draws() || marks.is_empty() {
            return background;
        }
        let id = self.id('p');
        let _ = write!(
            self.defs,
            "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" \
             width=\"{}\" height=\"{}\">",
            mm(tile.origin.x),
            mm(tile.origin.y),
            mm(side),
            mm(side)
        );
        if background.draws() {
            let _ = write!(
                self.defs,
                "<rect width=\"{}\" height=\"{}\"{}/>",
                mm(side),
                mm(side),
                background.attributes("fill")
            );
        }
        let _ = write!(
            self.defs,
            "<path d=\"{marks}\"{}/>",
            foreground.attributes("fill")
        );
        self.defs.push_str("</pattern>");
        server(&id)
    }
}

/// The paint of the server `id`.
fn server(id: &str) -> SvgPaint {
    SvgPaint::Value {
        value: format!("url(#{id})"),
        opacity: None,
    }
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

    /// The radius of the ellipse when it is a circle: its two radii as long
    /// and square to each other, whichever way they turn.
    fn circle(&self) -> Option<f64> {
        let length = |radius: Point| libm::hypot(radius.x, radius.y);
        let (x, y) = (length(self.radius_x), length(self.radius_y));
        let dot = self.radius_x.x * self.radius_y.x + self.radius_x.y * self.radius_y.y;
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0);
        (close(x, y) && close(dot, 0.0)).then_some(x)
    }

    /// A point of the page in the circle's coordinates.
    fn unit(&self, point: Point) -> (f64, f64) {
        let determinant = self.determinant();
        let (dx, dy) = (point.x - self.centre.x, point.y - self.centre.y);
        (
            (self.radius_y.y * dx - self.radius_y.x * dy) / determinant,
            (self.radius_x.x * dy - self.radius_x.y * dx) / determinant,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{SvgPaint, solid, stops};
    use crate::scene::{Colour, Stop};

    fn colour(rgba: [u8; 4]) -> Colour {
        Colour { rgba, spot: None }
    }

    #[test]
    fn a_colour_is_its_hex_and_its_alpha_an_opacity() {
        assert_eq!(
            solid(&colour([255, 0, 16, 255])).attributes("fill"),
            " fill=\"#ff0010\""
        );
        assert_eq!(
            solid(&colour([0, 0, 0, 51])).attributes("stroke"),
            " stroke=\"black\" stroke-opacity=\"0.2\""
        );
        assert_eq!(solid(&colour([9, 9, 9, 0])), SvgPaint::None);
        assert_eq!(SvgPaint::None.attributes("fill"), " fill=\"none\"");
    }

    /// Between `#000000` and `#ffffff80` straight mixing gives 159 over white
    /// at the middle, where premultiplied mixing gives 128 (E4-50's case):
    /// the stops between them hold the straight mix.
    #[test]
    fn stops_whose_colour_and_alpha_both_differ_are_cut_into_eight_parts() {
        let mut out = String::new();
        let gradient = [
            Stop {
                offset: 0,
                colour: colour([0, 0, 0, 255]),
            },
            Stop {
                offset: 1000,
                colour: colour([255, 255, 255, 128]),
            },
        ];
        stops(&mut out, &gradient);
        assert_eq!(out.matches("<stop ").count(), 9);
        assert!(out.starts_with("<stop offset=\"0\" stop-color=\"black\"/>"));
        assert!(out.contains(
            "<stop offset=\"0.5\" stop-color=\"#808080\" stop-opacity=\"0.750980392\"/>"
        ));
        assert!(
            out.ends_with(
                "<stop offset=\"1\" stop-color=\"#ffffff\" stop-opacity=\"0.501960784\"/>"
            )
        );
        // Only the colour, only the alpha, or a hard edge: no stop between.
        for (from, to, offset) in [
            ([0, 0, 0, 255], [255, 0, 0, 255], 1000),
            ([0, 0, 0, 255], [0, 0, 0, 0], 1000),
            ([0, 0, 0, 255], [255, 255, 255, 128], 0),
        ] {
            let mut out = String::new();
            let pair = [
                Stop {
                    offset: 0,
                    colour: colour(from),
                },
                Stop {
                    offset,
                    colour: colour(to),
                },
            ];
            stops(&mut out, &pair);
            assert_eq!(out.matches("<stop ").count(), 2, "{out}");
        }
    }
}
