// SPDX-License-Identifier: AGPL-3.0-or-later
//! The SVG drawings of the shapes v5 cannot draw (story E3-02), written as
//! the editor's `printsAsSvg` and `thermalSvgResource` write them
//! (`engine/thermal-svg.ts:13-72`) and its shape geometry computes them
//! (`core/geometry/shape-geometry.ts`), read from the v6 element instead of
//! the editor's v4 one, so that resvg draws the same dots.
//!
//! The text is the editor's, number for number, with the v6 values in the
//! editor's units: millimetres for lengths, fractions for permille. Three
//! things differ where v6 holds a value otherwise:
//!
//! - **Colours** are the v6 hex colour, swatches resolved, in lower case:
//!   `#rrggbb`, or `#rrggbbaa` when not opaque, where the editor wrote the
//!   CSS colour it held (`black` when it had none). resvg reads both alike,
//!   as the converter read the editor's colours (decision W4). A gradient
//!   stop's alpha becomes its `stop-opacity`, the shortest decimal that
//!   gives the same alpha, so an opaque colour with the editor's stop
//!   opacity of 0.5 is written as the editor wrote it.
//! - **A shape without a stroke** is written as the editor wrote a stroke 0
//!   wide, `stroke="#000000" stroke-width="0"`, with the default dash, cap
//!   and join. The converter drops a stroke that the editor's drawing did
//!   not draw, so a shape whose outline was `none` but wider than 0 is now
//!   drawn without the inset that outline gave it.
//! - **Rounded polygons and stars** write their full coordinates
//!   (`shapePathData`), whose last digit can differ from the browser's:
//!   ECMAScript leaves `Math.cos` and `Math.sin` approximate. The projection
//!   computes them with the `libm` crate, so a native build and the
//!   WebAssembly engine write the same text.

use std::f64::consts::PI;
use std::fmt::Write as _;

use crate::model::generated::{
    ColorRef, Element, ElementFillRule, Paint, PaintPattern, PathCommand, PathGenerator, Stroke,
    StrokeCap, StrokeDash, StrokeJoin,
};

use super::js::{n, number};
use super::{ProjectError, ProjectErrorCode, Projection};
use crate::v5::document as v5;

/// The editor's `printsAsSvg` (`thermal-svg.ts:13-23`): polygons, stars and
/// paths always; a rectangle, ellipse, triangle or line filled with a
/// pattern or a gradient, with a dashed or dotted stroke, a rectangle with
/// rounded corners, or a line with a round or square cap.
pub(super) fn drawn(element: &Element) -> bool {
    let (fill, stroke) = match element {
        Element::Polygon { .. } | Element::Star { .. } | Element::Path { .. } => return true,
        Element::Rectangle {
            corner_radius,
            fill,
            stroke,
            ..
        } => {
            if corner_radius.0 > 0 {
                return true;
            }
            (fill.as_ref(), stroke.as_ref())
        }
        Element::Ellipse { fill, stroke, .. } | Element::Triangle { fill, stroke, .. } => {
            (fill.as_ref(), stroke.as_ref())
        }
        Element::Line { stroke, .. } => {
            if stroke.cap != StrokeCap::Butt {
                return true;
            }
            (None, Some(stroke))
        }
        _ => return false,
    };
    let painted = match fill {
        Some(Paint::Pattern { .. }) => true,
        Some(Paint::Linear { stops, .. } | Paint::Radial { stops, .. }) => stops.len() >= 2,
        Some(Paint::Solid { .. }) | None => false,
    };
    painted || stroke.is_some_and(|stroke| stroke.dash != StrokeDash::Solid)
}

/// What a drawn element's drawing reads, in the editor's units.
struct Shape<'e> {
    id: &'e str,
    width: f64,
    height: f64,
    /// How many times its size the drawing declares ([`line_scale`]).
    scale: f64,
    fill: Option<&'e Paint>,
    stroke: Option<&'e Stroke>,
    opacity: f64,
}

/// The kind of drawn element and its own settings.
enum Kind<'e> {
    Rectangle {
        corner_radius: f64,
    },
    Ellipse,
    Line,
    Triangle,
    Path {
        commands: &'e [PathCommand],
        fill_rule: ElementFillRule,
        face_fills: &'e [ColorRef],
    },
    Polygon(Vertices),
}

/// What `shapeVertices` reads of a polygon or star.
#[derive(Clone, Copy)]
struct Vertices {
    star: bool,
    sides: i64,
    inner_radius: f64,
    rounded: f64,
    random_amount: f64,
    random_seed: u32,
}

/// Permille as the editor's fraction.
fn fraction(permille: i64) -> f64 {
    // Permille and micrometres are far inside f64's exact integers.
    #[allow(clippy::cast_precision_loss)]
    let value = permille as f64;
    value / 1000.0
}

/// The greatest height of a line's box of no height, in micrometres: v6
/// refuses 0, and 1 or 2 keeps any centre (mb-studio's `NO_HEIGHT`).
const NO_HEIGHT: i64 = 2;

/// The box the editor writes a line in (story E3-52, `flatLineBox` and
/// `drawingLineBox`, `core/geometry/line-geometry.ts`), from the box
/// `transform` its line crosses the middle of and its stroke `width` in
/// micrometres. v5 draws a line it draws itself along its box's diagonal, so
/// that line, not `drawn`, gets a box of no height about the same centre: 1
/// high for an odd height and 2 for an even one, so the centre stays. v5 cuts
/// a drawing to its box, so a `drawn` line whose box has no height gets a box
/// as tall as its stroke, about the same centre: its height raised by 1 where
/// the difference is odd. Any other box is returned as it is.
pub(super) fn line_box(transform: v5::Transform, width: i64, drawn: bool) -> v5::Transform {
    let height = transform.height;
    if drawn {
        if height > NO_HEIGHT {
            return transform;
        }
        let stroke = height.max(width);
        let tall = if (stroke - height) % 2 == 0 {
            stroke
        } else {
            stroke + 1
        };
        v5::Transform {
            y: transform.y - (tall - height) / 2,
            height: tall,
            ..transform
        }
    } else {
        if height <= NO_HEIGHT {
            return transform;
        }
        let flat = if height % 2 == 1 { 1 } else { 2 };
        v5::Transform {
            y: transform.y + (height - flat) / 2,
            height: flat,
            ..transform
        }
    }
}

/// How many times its box's size the drawing of a line that [`line_box`]
/// made as tall as its stroke `width` declares (`drawingScale`,
/// `core/geometry/line-geometry.ts`). resvg draws a drawing at the size it
/// declares, at 96 dpi, and draws an outline no wider than one such pixel,
/// 0.2646 mm, as a faint hairline, which a box that thin loses: such an
/// outline's drawing declares 8 times its size, or the smallest whole number
/// of times above that which makes the outline wider than a pixel, and
/// prints whole rows where the renderer places its box, as it places a
/// solid line of that width. A wider outline's keeps its size, 1.
pub(super) fn line_scale(width: i64) -> i64 {
    if width <= 0 || width * 96 > 25_400 {
        1
    } else {
        (25_400 / (96 * width) + 1).max(8)
    }
}

impl Projection<'_> {
    /// The SVG text of a drawn element (`thermalSvgResource`), drawn in the
    /// size of `placed`, the box the v5 element is written with; `None` for
    /// an element [`drawn`] does not draw.
    pub(super) fn drawing(
        &self,
        index: usize,
        element: &Element,
        placed: &v5::Transform,
    ) -> Result<Option<String>, ProjectError> {
        let (shape, kind) = match element {
            Element::Rectangle {
                id,
                fill,
                stroke,
                opacity,
                corner_radius,
                ..
            } => (
                (id, fill.as_ref(), stroke.as_ref(), opacity),
                Kind::Rectangle {
                    corner_radius: fraction(corner_radius.0),
                },
            ),
            Element::Ellipse {
                id,
                fill,
                stroke,
                opacity,
                ..
            } => ((id, fill.as_ref(), stroke.as_ref(), opacity), Kind::Ellipse),
            Element::Triangle {
                id,
                fill,
                stroke,
                opacity,
                ..
            } => (
                (id, fill.as_ref(), stroke.as_ref(), opacity),
                Kind::Triangle,
            ),
            Element::Line {
                id,
                stroke,
                opacity,
                ..
            } => ((id, None, Some(stroke), opacity), Kind::Line),
            Element::Polygon {
                id,
                fill,
                stroke,
                opacity,
                sides,
                rounded,
                random_amount,
                random_seed,
                ..
            } => (
                (id, fill.as_ref(), stroke.as_ref(), opacity),
                Kind::Polygon(Vertices {
                    star: false,
                    sides: *sides,
                    inner_radius: 0.45,
                    rounded: fraction(rounded.0),
                    random_amount: fraction(random_amount.0),
                    random_seed: random_seed.unwrap_or(1),
                }),
            ),
            Element::Star {
                id,
                fill,
                stroke,
                opacity,
                points,
                inner_radius,
                rounded,
                random_amount,
                random_seed,
                ..
            } => (
                (id, fill.as_ref(), stroke.as_ref(), opacity),
                Kind::Polygon(Vertices {
                    star: true,
                    sides: *points,
                    inner_radius: fraction(inner_radius.0),
                    rounded: fraction(rounded.0),
                    random_amount: fraction(random_amount.0),
                    random_seed: random_seed.unwrap_or(1),
                }),
            ),
            Element::Path {
                id,
                fill,
                stroke,
                opacity,
                commands,
                fill_rule,
                generator,
                ..
            } => (
                (id, fill.as_ref(), stroke.as_ref(), opacity),
                Kind::Path {
                    commands,
                    fill_rule: *fill_rule,
                    face_fills: match generator {
                        Some(PathGenerator::Box3d { face_fills, .. }) => face_fills,
                        _ => &[],
                    },
                },
            ),
            _ => return Ok(None),
        };
        if !drawn(element) {
            return Ok(None);
        }
        let (id, fill, stroke, opacity) = shape;
        // A line whose box `line_box` made as tall as its stroke.
        let scale = match element {
            Element::Line {
                stroke, transform, ..
            } if i64::try_from(transform.height.0.get()).ok() != Some(placed.height) => {
                line_scale(stroke.width.0)
            }
            _ => 1,
        };
        let shape = Shape {
            id: id.as_str(),
            width: fraction(placed.width),
            height: fraction(placed.height),
            // A whole number of at most 265.
            #[allow(clippy::cast_precision_loss)]
            scale: scale as f64,
            fill,
            stroke,
            opacity: fraction(opacity.0),
        };
        self.svg(index, &shape, &kind).map(Some)
    }

    fn svg(
        &self,
        index: usize,
        shape: &Shape<'_>,
        kind: &Kind<'_>,
    ) -> Result<String, ProjectError> {
        let (width, height) = (shape.width, shape.height);
        let id = escape(shape.id);
        let fill = match shape.fill {
            None => "none".to_owned(),
            Some(Paint::Solid { color }) => self.svg_colour(color, index)?,
            Some(Paint::Pattern { .. }) => format!("url(#pattern-{id})"),
            Some(Paint::Linear { .. } | Paint::Radial { .. }) => format!("url(#gradient-{id})"),
        };
        // A stroke the converter dropped was 0 wide or not drawn: written 0
        // wide, in the editor's default black.
        let (stroke, stroke_width, dash, cap, join) = match shape.stroke {
            None => (
                "#000000".to_owned(),
                0.0,
                StrokeDash::Solid,
                StrokeCap::Butt,
                StrokeJoin::Miter,
            ),
            Some(stroke) => {
                let Paint::Solid { color } = &stroke.paint else {
                    return Err(self.error(ProjectErrorCode::Unsupported, Some(index)));
                };
                (
                    self.svg_colour(color, index)?,
                    fraction(stroke.width.0).max(0.0),
                    stroke.dash,
                    stroke.cap,
                    stroke.join,
                )
            }
        };
        let cap = match cap {
            StrokeCap::Butt => "butt",
            StrokeCap::Round => "round",
            StrokeCap::Square => "square",
        };
        let join = match join {
            StrokeJoin::Miter => "miter",
            StrokeJoin::Round => "round",
            StrokeJoin::Bevel => "bevel",
        };
        let dash = match dash {
            StrokeDash::Dashed => "3 2",
            StrokeDash::Dotted => "0.6 1.4",
            StrokeDash::Solid => "none",
        };
        let paint = format!(
            "stroke=\"{stroke}\" stroke-width=\"{}\" stroke-dasharray=\"{dash}\" \
             stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\" opacity=\"{}\"",
            n(stroke_width),
            n(shape.opacity.clamp(0.0, 1.0)),
        );
        let style = format!("fill=\"{fill}\" {paint}");
        // Native SDK shapes keep their outline inside the box; so do these.
        let inset = stroke_width / 2.0;
        let content = match kind {
            Kind::Rectangle { corner_radius } => format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" {style}/>",
                n(inset),
                n(inset),
                n((width - stroke_width).max(0.0)),
                n((height - stroke_width).max(0.0)),
                n((width.min(height) / 2.0).min(*corner_radius).max(0.0)),
            ),
            Kind::Ellipse => format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\" {style}/>",
                n(width / 2.0),
                n(height / 2.0),
                n((width / 2.0 - inset).max(0.0)),
                n((height / 2.0 - inset).max(0.0)),
            ),
            Kind::Line => format!(
                "<line x1=\"0\" y1=\"{}\" x2=\"{}\" y2=\"{}\" fill=\"none\" {paint}/>",
                n(height / 2.0),
                n(width),
                n(height / 2.0),
            ),
            Kind::Triangle => format!(
                "<polygon points=\"{},0 {},{} 0,{}\" {style}/>",
                n(width / 2.0),
                n(width),
                n(height),
                n(height),
            ),
            Kind::Path {
                commands,
                face_fills,
                ..
            } if !face_fills.is_empty() => {
                let mut content = String::new();
                for (face, commands) in subpaths(commands).into_iter().enumerate() {
                    let face_fill = match face_fills.get(face) {
                        Some(colour) => self.svg_colour(colour, index)?,
                        None => "none".to_owned(),
                    };
                    let _ = write!(
                        content,
                        "<path d=\"{}\" fill=\"{face_fill}\" stroke=\"{stroke}\" \
                         stroke-width=\"{}\" stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"/>",
                        path_data(commands, width, height),
                        n(stroke_width),
                    );
                }
                content
            }
            Kind::Path {
                commands,
                fill_rule,
                ..
            } => format!(
                "<path d=\"{}\" fill-rule=\"{}\" {style}/>",
                path_data(commands, width, height),
                match fill_rule {
                    ElementFillRule::Nonzero => "nonzero",
                    ElementFillRule::Evenodd => "evenodd",
                },
            ),
            Kind::Polygon(vertices) if vertices.rounded > 0.0 => format!(
                "<path d=\"{}\" {style}/>",
                shape_path_data(*vertices, width, height),
            ),
            Kind::Polygon(vertices) => {
                let points: Vec<String> = shape_vertices(*vertices)
                    .into_iter()
                    .map(|(x, y)| format!("{},{}", n(x * width), n(y * height)))
                    .collect();
                format!("<polygon points=\"{}\" {style}/>", points.join(" "))
            }
        };
        let defs = match shape.fill {
            Some(Paint::Linear { angle, stops }) => format!(
                "<linearGradient id=\"gradient-{id}\" x1=\"0%\" y1=\"0%\" x2=\"100%\" y2=\"0%\" \
                 gradientTransform=\"rotate({} .5 .5)\">{}</linearGradient>",
                n(fraction(angle.0)),
                self.stops(stops, index)?,
            ),
            Some(Paint::Radial { stops, .. }) => format!(
                "<radialGradient id=\"gradient-{id}\" cx=\"50%\" cy=\"50%\" r=\"50%\">{}</radialGradient>",
                self.stops(stops, index)?,
            ),
            Some(Paint::Pattern {
                background,
                foreground,
                pattern,
                scale,
            }) => {
                let scale =
                    fraction(i64::try_from(scale.get()).unwrap_or(i64::MAX)).clamp(0.5, 20.0);
                let size = n(scale);
                let foreground = self.svg_colour(foreground, index)?;
                let background = self.svg_colour(background, index)?;
                let square =
                    format!("<rect width=\"{size}\" height=\"{size}\" fill=\"{background}\"/>");
                let content = match pattern {
                    PaintPattern::Dots => format!(
                        "{square}<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{foreground}\"/>",
                        n(scale / 2.0),
                        n(scale / 2.0),
                        n(scale * 0.12),
                    ),
                    PaintPattern::Diagonal => format!(
                        "{square}<path d=\"M0 {size}L{size} 0\" stroke=\"{foreground}\" stroke-width=\"{}\"/>",
                        n(scale * 0.2),
                    ),
                    PaintPattern::Grid => format!(
                        "{square}<path d=\"M0 0H{size}M0 0V{size}\" stroke=\"{foreground}\" stroke-width=\"{}\"/>",
                        n(scale * 0.1),
                    ),
                };
                format!(
                    "<pattern id=\"pattern-{id}\" patternUnits=\"userSpaceOnUse\" width=\"{size}\" \
                     height=\"{size}\">{content}</pattern>"
                )
            }
            Some(Paint::Solid { .. }) | None => String::new(),
        };
        let (declared_width, declared_height) = (n(width * shape.scale), n(height * shape.scale));
        let (width, height) = (n(width), n(height));
        Ok(format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" \
             width=\"{declared_width}mm\" height=\"{declared_height}mm\"><defs>{defs}</defs>{content}</svg>"
        ))
    }

    /// A gradient's stops (`gradientStops`): the colour without its alpha,
    /// and the alpha as `stop-opacity`.
    fn stops(
        &self,
        stops: &[crate::model::generated::GradientStop],
        index: usize,
    ) -> Result<String, ProjectError> {
        let mut text = String::new();
        for stop in stops {
            let colour = self.svg_colour(&stop.color, index)?;
            let (rgb, alpha) = colour.split_at(7);
            let alpha = if alpha.is_empty() {
                255
            } else {
                u8::from_str_radix(alpha, 16).unwrap_or(255)
            };
            let _ = write!(
                text,
                "<stop offset=\"{}%\" stop-color=\"{rgb}\" stop-opacity=\"{}\"/>",
                n(fraction(stop.offset.0).clamp(0.0, 1.0) * 100.0),
                stop_opacity(alpha),
            );
        }
        Ok(text)
    }

    /// A colour as a drawing writes it: the hex value, swatches resolved, in
    /// lower case, `#rrggbb` when opaque and `#rrggbbaa` otherwise.
    fn svg_colour(&self, colour: &ColorRef, index: usize) -> Result<String, ProjectError> {
        let hex = match colour {
            ColorRef::HexAlpha(hex) => hex.as_str(),
            ColorRef::SwatchRef { swatch } => self
                .document
                .swatches
                .iter()
                .find(|candidate| candidate.id == *swatch)
                .map(|swatch| swatch.color.as_str())
                .ok_or(self.error(ProjectErrorCode::Reference, Some(index)))?,
        };
        let valid = (hex.len() == 7 || hex.len() == 9)
            && hex.starts_with('#')
            && hex[1..].bytes().all(|byte| byte.is_ascii_hexdigit());
        if !valid {
            return Err(self.error(ProjectErrorCode::OutOfRange, Some(index)));
        }
        let hex = hex.to_ascii_lowercase();
        Ok(match hex.strip_suffix("ff") {
            Some(opaque) if hex.len() == 9 => opaque.to_owned(),
            _ => hex,
        })
    }
}

/// The `stop-opacity` of an alpha: `1` when opaque, otherwise the shortest
/// decimal, of three places at most, that the converter reads back as this
/// alpha (`round(255 × opacity)`), the closest to it of those.
fn stop_opacity(alpha: u8) -> String {
    if alpha == 255 {
        return "1".to_owned();
    }
    let target = f64::from(alpha) / 255.0;
    for scale in [10u32, 100, 1000] {
        let best = (0..=scale)
            .map(|step| f64::from(step) / f64::from(scale))
            .filter(|&opacity| (255.0 * opacity).round() == f64::from(alpha))
            .min_by(|a, b| (a - target).abs().total_cmp(&(b - target).abs()));
        if let Some(opacity) = best {
            return number(opacity);
        }
    }
    n(target)
}

/// Text in an attribute, as `escapeXml` writes it.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// `pathSubpaths` (`core/geometry/canvas-geometry.ts:86-98`): a new subpath
/// at each `M` but a first.
fn subpaths(commands: &[PathCommand]) -> Vec<&[PathCommand]> {
    let mut result = Vec::new();
    let mut start = 0;
    for (index, command) in commands.iter().enumerate() {
        if matches!(command, PathCommand::M { .. }) && index > start {
            result.push(&commands[start..index]);
            start = index;
        }
    }
    if start < commands.len() {
        result.push(&commands[start..]);
    }
    result
}

/// `pathData`: each command's letter and its values scaled to the box,
/// x by the width and y by the height.
fn path_data(commands: &[PathCommand], width: f64, height: f64) -> String {
    commands
        .iter()
        .map(|command| {
            let (letter, values): (char, &[f64]) = match command {
                PathCommand::M { values } => ('M', values),
                PathCommand::L { values } => ('L', values),
                PathCommand::C { values } => ('C', values),
                PathCommand::Q { values } => ('Q', values),
                PathCommand::Z { .. } => return "Z".to_owned(),
            };
            let values: Vec<String> = values
                .iter()
                .enumerate()
                .map(|(index, value)| n(value * if index % 2 == 1 { height } else { width }))
                .collect();
            format!("{letter}{}", values.join(" "))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `shapeVertices` (`shape-geometry.ts:4-43`) of a polygon or star: unit
/// coordinates of its corners, three per corner when rounded.
fn shape_vertices(vertices: Vertices) -> Vec<(f64, f64)> {
    let sides = vertices.sides.clamp(3, 24);
    let count = if vertices.star { sides * 2 } else { sides };
    let rounded = vertices.rounded.clamp(0.0, 0.45);
    let random = vertices.random_amount.clamp(0.0, 0.45);
    let mut seed = vertices.random_seed;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(seed) / 4_294_967_296.0
    };
    // At most 48 corners: exact in f64.
    #[allow(clippy::cast_precision_loss)]
    let total = count as f64;
    let mut points = Vec::new();
    for index in 0..count {
        let base = if vertices.star && index % 2 == 1 {
            vertices.inner_radius.clamp(0.1, 0.9)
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

/// `shapePathData` (`shape-geometry.ts:46-73`): a rounded polygon or star as
/// quadratic corners, at full precision.
fn shape_path_data(vertices: Vertices, width: f64, height: f64) -> String {
    let points = shape_vertices(vertices);
    let point = |(x, y): (f64, f64)| format!("{} {}", number(x * width), number(y * height));
    let rounded = vertices.rounded.clamp(0.0, 0.45);
    if rounded == 0.0 || !points.len().is_multiple_of(3) {
        let rest: Vec<String> = points[1..]
            .iter()
            .map(|&item| format!("L {}", point(item)))
            .collect();
        return format!("M {} {} Z", point(points[0]), rest.join(" "));
    }
    let mut commands = Vec::new();
    for index in (0..points.len()).step_by(3) {
        let (before, corner, after) = (points[index], points[index + 1], points[index + 2]);
        if index == 0 {
            commands.push(format!("M {}", point(before)));
        }
        commands.push(format!("Q {} {}", point(corner), point(after)));
        commands.push(format!("L {}", point(points[(index + 3) % points.len()])));
    }
    format!("{} Z", commands.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// mb-studio's `drawingScale` at the same widths: 8 times from 0.034 mm
    /// to 0.264 mm, more below, and the drawing's own size once the outline
    /// is wider than a 96 dpi pixel, 0.2646 mm, or has no width.
    #[test]
    fn a_thin_outline_declares_its_drawing_8_times_its_size() {
        let widths = [0, 30, 33, 34, 100, 264, 265, 300];
        let scales: Vec<i64> = widths.iter().map(|&width| line_scale(width)).collect();
        assert_eq!(scales, [1, 9, 9, 8, 8, 8, 1, 1]);
    }

    #[test]
    fn stop_opacities_are_the_shortest_decimal_of_the_alpha() {
        assert_eq!(stop_opacity(255), "1");
        assert_eq!(stop_opacity(0), "0");
        // round(255 × 0.5) = 128.
        assert_eq!(stop_opacity(0x80), "0.5");
        assert_eq!(stop_opacity(0x40), "0.25");
        assert_eq!(stop_opacity(179), "0.7");
        assert_eq!(stop_opacity(1), "0.004");
    }

    #[test]
    fn subpaths_start_at_each_move_but_the_first() {
        let m = PathCommand::M { values: [0.0, 0.0] };
        let l = PathCommand::L { values: [1.0, 1.0] };
        let z = PathCommand::Z { values: Vec::new() };
        let commands = [m.clone(), l.clone(), z, m.clone(), l.clone(), m];
        let lengths: Vec<usize> = subpaths(&commands).iter().map(|part| part.len()).collect();
        assert_eq!(lengths, [3, 2, 1]);
        assert_eq!(subpaths(&[l]).len(), 1);
        assert!(subpaths(&[]).is_empty());
    }
}
