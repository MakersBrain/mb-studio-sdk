// SPDX-License-Identifier: AGPL-3.0-or-later
//! A placed SVG as items of the scene (story E4-07): its usvg tree's paths,
//! gradients, images, clips and opacity, never a raster first, so that a PDF
//! or an SVG keeps it as vectors and every backend draws it at its own
//! resolution.
//!
//! The SVG is contained in its element's box, as the canvas draws it
//! (`object-fit: contain`) and as v5 pastes it, and clipped to the
//! rectangle it fills there, as the canvas's `<img>` and v5's raster of the
//! SVG clip it. Every transform of the tree is applied to its coordinates,
//! so that a placed SVG holds lengths and coordinates in micrometres on the
//! page, whole nanometres within [`MAX_COORDINATE`](super::MAX_COORDINATE),
//! as the rest of the scene does:
//!
//! - **Paths** keep their fill rule and paint order. An outline whose
//!   transform scales evenly (and turns, mirrors or moves) keeps its width,
//!   dashes, caps, joins and miter limit, scaled; under any other transform
//!   the outline is drawn as the filled shape it covers, as resvg strokes it
//!   before the transform.
//! - **Paints**: a colour keeps the SVG's `fill-opacity` or
//!   `stroke-opacity` as its alpha, and a gradient becomes an
//!   [`Axial`](super::Paint::Axial) or [`Elliptical`](super::Paint::Elliptical)
//!   paint on the page, its stops' opacity times the paint's in their alpha,
//!   as resvg rounds them.
//! - **Groups**: a group's opacity is its own, composited inside its
//!   element ([`Group::opacity`]), as SVG composites a `<g>`; a group whose
//!   only item is a shape painted once has its opacity multiplied into that
//!   paint instead, which draws the same. A clip path becomes a
//!   [`Clip`]: one shape, the [`Union`](Clip::Union) of several, and the
//!   [`Intersection`](Clip::Intersection) with its own clip path.
//! - **Images**: an embedded PNG or JPEG is an [`Image`] whose bytes the
//!   scene keeps ([`PageScene::embedded`](super::PageScene::embedded)); an
//!   embedded SVG is drawn from its own tree.
//!
//! What the scene cannot draw as vectors in every backend it leaves out and
//! reports ([`PageScene::left_out`](super::PageScene::left_out)), drawing the
//! rest: text (usvg is built without text, as v5 draws placed SVGs with
//! resvg), filters, masks and blend modes (the group is drawn without them),
//! pattern paints, and embedded GIF and WebP images (story E5-11).
//!
//! An SVG that refers to anything outside itself is refused, as v5 refuses
//! it (`v5/resources.rs`); an `<image>` whose reference is not a data URL is
//! never read, from a file or anywhere else.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use resvg::usvg;
use usvg::roxmltree;
use usvg::tiny_skia_path::{self, PathSegment, PathStroker};

use super::build::{coordinate, point};
use super::error::SceneErrorCode;
use super::image::{source_rect, target};
use super::media::Media;
use super::types::{
    Cap, Clip, Colour, FillRule, Fit, Geometry, Group, Image, Item, Join, Paint, PathCommand, Rect,
    Shape, Spread, Stop, Stroke, SvgPart, Transform,
};
use super::{MAX_SVG_COMMANDS, MAX_SVG_NESTING};

/// The namespace of SVG's elements, whose `text` the scene reports.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// A placed SVG's tree, and whether its source has text, which usvg built
/// without text leaves out.
pub(super) struct ParsedSvg {
    tree: usvg::Tree,
    text: bool,
}

/// The tree of an SVG's bytes, as usvg reads them for v5 (`v5/resources.rs`),
/// but with no reference outside the SVG resolved.
pub(super) fn parse(bytes: &[u8]) -> Result<ParsedSvg, SceneErrorCode> {
    let text = std::str::from_utf8(bytes).map_err(|_| SceneErrorCode::Resource)?;
    if crate::v5::resources::refers_outside(text) {
        return Err(SceneErrorCode::Resource);
    }
    let document = xml(text).ok_or(SceneErrorCode::Resource)?;
    let nested_text = Arc::new(AtomicBool::new(false));
    let options = options(Arc::clone(&nested_text));
    let tree =
        usvg::Tree::from_xmltree(&document, &options).map_err(|_| SceneErrorCode::Resource)?;
    Ok(ParsedSvg {
        tree,
        text: has_text(&document) || nested_text.load(Ordering::Relaxed),
    })
}

/// The XML of an SVG, read as usvg reads it (`Tree::from_str`).
fn xml(text: &str) -> Option<roxmltree::Document<'_>> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..roxmltree::ParsingOptions::default()
    };
    roxmltree::Document::parse_with_options(text, options).ok()
}

/// Whether an SVG has a `text` element, used or not.
fn has_text(document: &roxmltree::Document<'_>) -> bool {
    document.descendants().any(|node| {
        node.is_element()
            && node.tag_name().name() == "text"
            && node.tag_name().namespace() == Some(SVG_NAMESPACE)
    })
}

/// usvg's options, but that an `<image>` is read only from a data URL,
/// never from a file as usvg's default reads it, and that an SVG embedded
/// that way with text sets `nested_text`.
fn options(nested_text: Arc<AtomicBool>) -> usvg::Options<'static> {
    let data = usvg::ImageHrefResolver::default_data_resolver();
    usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(move |mime, bytes, options| {
                let kind = data(mime, Arc::clone(&bytes), options)?;
                if matches!(kind, usvg::ImageKind::SVG(_))
                    && std::str::from_utf8(&bytes)
                        .ok()
                        .and_then(xml)
                        .is_some_and(|document| has_text(&document))
                {
                    nested_text.store(true, Ordering::Relaxed);
                }
                Some(kind)
            }),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    }
}

/// The items of a placed SVG, contained in `bounds`, and the rectangle they
/// are clipped to: where the SVG's own size lands in the box.
pub(super) fn place(
    media: &mut Media<'_>,
    parsed: &ParsedSvg,
    element: usize,
    bounds: Rect,
    alpha: u16,
) -> Result<(Vec<Item>, Clip), SceneErrorCode> {
    let size = parsed.tree.size();
    let (width, height) = (f64::from(size.width()), f64::from(size.height()));
    let wider = match (bounds.width * height).partial_cmp(&(bounds.height * width)) {
        Some(std::cmp::Ordering::Greater) => Some(true),
        Some(std::cmp::Ordering::Less) => Some(false),
        _ => None,
    };
    let shown =
        target(bounds, width, height, Fit::Contain, wider).ok_or(SceneErrorCode::OutOfRange)?;
    let scale = if wider == Some(true) {
        bounds.height / height
    } else {
        bounds.width / width
    };
    let placement = Affine {
        a: scale,
        b: 0.0,
        c: 0.0,
        d: scale,
        e: bounds.x + (bounds.width - width * scale) / 2.0,
        f: bounds.y + (bounds.height - height * scale) / 2.0,
    };
    if parsed.text {
        media.leave_out(element, SvgPart::Text);
    }
    let mut converter = Converter {
        media,
        element,
        bounds,
        alpha,
    };
    let items = converter.group(parsed.tree.root(), placement)?;
    if nesting(&items) > MAX_SVG_NESTING {
        return Err(SceneErrorCode::Limit);
    }
    Ok((items, Clip::Rect(shown)))
}

/// How deep items nest: one for each group inside another and each union or
/// intersection inside a clip, on the deepest way down.
fn nesting(items: &[Item]) -> usize {
    items
        .iter()
        .map(|item| match item {
            Item::Group(group) => {
                1 + nesting(&group.items).max(group.clip.as_ref().map_or(0, clip_nesting))
            }
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

fn clip_nesting(clip: &Clip) -> usize {
    match clip {
        Clip::Union { clips } | Clip::Intersection { clips } => {
            1 + clips.iter().map(clip_nesting).max().unwrap_or(0)
        }
        _ => 0,
    }
}

/// An affine map in `f64`: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Affine {
    /// usvg's transform, whose `f32` values an `f64` holds exactly.
    fn of(transform: usvg::Transform) -> Self {
        Self {
            a: f64::from(transform.sx),
            b: f64::from(transform.ky),
            c: f64::from(transform.kx),
            d: f64::from(transform.sy),
            e: f64::from(transform.tx),
            f: f64::from(transform.ty),
        }
    }

    /// `self` after `inner`.
    fn then(self, inner: Self) -> Self {
        Self {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            e: self.a * inner.e + self.c * inner.f + self.e,
            f: self.b * inner.e + self.d * inner.f + self.f,
        }
    }

    fn apply(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }

    /// Where it takes a vector, which moving does not change.
    fn vector(self, x: f64, y: f64) -> (f64, f64) {
        (self.a * x + self.c * y, self.b * x + self.d * y)
    }

    fn determinant(self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// The factor it scales every length by, when it scales evenly and turns,
    /// mirrors or moves, so that an outline keeps its shape: its two columns
    /// as long and square to each other, to within usvg's `f32` rounding.
    fn even_scale(self) -> Option<f64> {
        let across = self.a * self.a + self.b * self.b;
        let down = self.c * self.c + self.d * self.d;
        let skew = self.a * self.c + self.b * self.d;
        let tolerance = 1e-6 * across.max(down);
        (across > 0.0 && (across - down).abs() <= tolerance && skew.abs() <= tolerance)
            .then(|| self.determinant().abs().sqrt())
    }

    /// As tiny-skia's `f32` transform, for its stroker.
    #[allow(clippy::cast_possible_truncation)]
    fn to_tiny_skia(self) -> usvg::Transform {
        usvg::Transform::from_row(
            self.a as f32,
            self.b as f32,
            self.c as f32,
            self.d as f32,
            self.e as f32,
            self.f as f32,
        )
    }
}

/// A ratio of a [`Transform::Matrix`], rounded to 10^-9, so that its JSON
/// form reads back exactly.
fn ratio(value: f64) -> f64 {
    (value * 1e9).round() / 1e9
}

/// An opacity as resvg turns it into an alpha (`to_u8`).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn alpha_byte(opacity: f32) -> u8 {
    (opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// The conversion of one placement of a placed SVG.
struct Converter<'m, 'd> {
    media: &'m mut Media<'d>,
    /// The element's index, for what is left out.
    element: usize,
    /// The element's box: each shape's [`Shape::bounds`].
    bounds: Rect,
    /// The element's alpha, every item's.
    alpha: u16,
}

impl Converter<'_, '_> {
    fn leave_out(&mut self, part: SvgPart) {
        self.media.leave_out(self.element, part);
    }

    /// The items of a group's children, in paint order.
    fn children(&mut self, group: &usvg::Group, at: Affine) -> Result<Vec<Item>, SceneErrorCode> {
        let mut items = Vec::new();
        for node in group.children() {
            match node {
                usvg::Node::Group(group) => items.extend(self.group(group, at)?),
                usvg::Node::Path(path) => items.extend(self.path(path, at)?),
                usvg::Node::Image(image) => items.extend(self.image(image, at)?),
                // usvg built without text makes none.
                usvg::Node::Text(_) => self.leave_out(SvgPart::Text),
            }
        }
        Ok(items)
    }

    /// A group's items: its children, as they are when the group only
    /// places them, or in a [`Group`] that clips them or composites them at
    /// the group's opacity.
    fn group(&mut self, group: &usvg::Group, parent: Affine) -> Result<Vec<Item>, SceneErrorCode> {
        let at = parent.then(Affine::of(group.transform()));
        if !group.filters().is_empty() {
            self.leave_out(SvgPart::Filter);
        }
        if group.mask().is_some() {
            self.leave_out(SvgPart::Mask);
        }
        if group.blend_mode() != usvg::BlendMode::Normal {
            self.leave_out(SvgPart::BlendMode);
        }
        let mut items = self.children(group, at)?;
        // `round` of an opacity from 0 to 1, times 1000.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let opacity = (f64::from(group.opacity().get()) * 1000.0).round() as u16;
        if items.is_empty() || opacity == 0 {
            return Ok(Vec::new());
        }
        let opacity = (opacity < 1000).then_some(opacity);
        let clip = group
            .clip_path()
            .map(|clip| self.clip(clip, at))
            .transpose()?;
        if clip.is_none() {
            match opacity {
                None => return Ok(items),
                Some(opacity) if fold(&mut items, opacity) => return Ok(items),
                Some(_) => {}
            }
        }
        Ok(vec![Item::Group(Group {
            element: None,
            locked: false,
            transform: None,
            clip,
            code: None,
            opacity,
            items,
        })])
    }

    /// A path's shapes: one with its fill and its outline, or, when it
    /// paints its outline first, one with the outline and then one with the
    /// fill; an outline drawn as the filled shape it covers is a shape of its
    /// own.
    fn path(&mut self, path: &usvg::Path, at: Affine) -> Result<Vec<Item>, SceneErrorCode> {
        if !path.is_visible() {
            return Ok(Vec::new());
        }
        // A fill of a path with no width or no height draws nothing, as resvg
        // skips it.
        let bounds = path.data().bounds();
        let fill = match path.fill() {
            Some(fill) if bounds.width() > 0.0 && bounds.height() > 0.0 => self
                .paint(fill.paint(), fill.opacity().get(), at)?
                .map(|paint| (paint, fill.rule())),
            _ => None,
        };
        let (stroke, outline) = match path.stroke() {
            None => (None, None),
            Some(stroke) => match self.paint(stroke.paint(), stroke.opacity().get(), at)? {
                None => (None, None),
                Some(paint) => match at.even_scale() {
                    Some(scale) => (Some(self.stroke(stroke, paint, scale)?), None),
                    None => (None, self.outline(path.data(), stroke, paint, at)?),
                },
            },
        };
        let commands = if fill.is_some() || stroke.is_some() {
            self.commands(path.data(), at)?
        } else {
            Vec::new()
        };
        let fill_rule = match fill.as_ref().map(|(_, rule)| *rule) {
            Some(usvg::FillRule::EvenOdd) => FillRule::Evenodd,
            _ => FillRule::Nonzero,
        };
        let shape = |fill: Option<Paint>, stroke: Option<Stroke>| {
            Item::Shape(Shape {
                bounds: self.bounds,
                geometry: Geometry::Path {
                    commands: commands.clone(),
                    fill_rule,
                },
                fill,
                stroke,
                alpha: self.alpha,
            })
        };
        let fill = fill.map(|(paint, _)| paint);
        let mut shapes = Vec::new();
        let stroke_first = path.paint_order() == usvg::PaintOrder::StrokeAndFill;
        match (fill, stroke) {
            (None, None) => {}
            (Some(fill), Some(stroke)) if stroke_first => {
                shapes.push(shape(None, Some(stroke)));
                shapes.push(shape(Some(fill), None));
            }
            (fill, stroke) => shapes.push(shape(fill, stroke)),
        }
        if let Some(outline) = outline {
            if stroke_first {
                shapes.insert(0, outline);
            } else {
                shapes.push(outline);
            }
        }
        Ok(shapes)
    }

    /// Counts `count` more commands of the page's placed SVGs, refused past
    /// [`MAX_SVG_COMMANDS`].
    fn count(&mut self, count: usize) -> Result<(), SceneErrorCode> {
        self.media.svg_commands = self.media.svg_commands.saturating_add(count);
        if self.media.svg_commands > MAX_SVG_COMMANDS {
            return Err(SceneErrorCode::Limit);
        }
        Ok(())
    }

    /// A path's commands on the page.
    fn commands(
        &mut self,
        path: &tiny_skia_path::Path,
        at: Affine,
    ) -> Result<Vec<PathCommand>, SceneErrorCode> {
        self.count(path.verbs().len())?;
        let map = |point_at: tiny_skia_path::Point| {
            let (x, y) = at.apply(f64::from(point_at.x), f64::from(point_at.y));
            point(x, y).ok_or(SceneErrorCode::OutOfRange)
        };
        path.segments()
            .map(|segment| {
                Ok(match segment {
                    PathSegment::MoveTo(to) => PathCommand::MoveTo(map(to)?),
                    PathSegment::LineTo(to) => PathCommand::LineTo(map(to)?),
                    PathSegment::QuadTo(control, to) => {
                        PathCommand::QuadTo(map(control)?, map(to)?)
                    }
                    PathSegment::CubicTo(first, second, to) => {
                        PathCommand::CubicTo(map(first)?, map(second)?, map(to)?)
                    }
                    PathSegment::Close => PathCommand::Close,
                })
            })
            .collect()
    }

    /// An outline under a transform that scales evenly by `scale`.
    fn stroke(
        &self,
        stroke: &usvg::Stroke,
        paint: Paint,
        scale: f64,
    ) -> Result<Stroke, SceneErrorCode> {
        let length =
            |value: f32| coordinate(f64::from(value) * scale).ok_or(SceneErrorCode::OutOfRange);
        Ok(Stroke {
            paint,
            width: length(stroke.width().get())?,
            dash: stroke
                .dasharray()
                .unwrap_or_default()
                .iter()
                .map(|value| length(*value))
                .collect::<Result<_, _>>()?,
            dash_offset: if stroke.dasharray().is_some() {
                length(stroke.dashoffset())?
            } else {
                0.0
            },
            cap: match stroke.linecap() {
                usvg::LineCap::Butt => Cap::Butt,
                usvg::LineCap::Round => Cap::Round,
                usvg::LineCap::Square => Cap::Square,
            },
            join: match stroke.linejoin() {
                // SVG 2's `miter-clip` is drawn as a miter.
                usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => Join::Miter,
                usvg::LineJoin::Round => Join::Round,
                usvg::LineJoin::Bevel => Join::Bevel,
            },
            // A ratio, which `coordinate` keeps to whole thousandths within
            // the scene's bound, as it keeps every length.
            miter_limit: coordinate(f64::from(stroke.miterlimit().get()))
                .ok_or(SceneErrorCode::OutOfRange)?,
        })
    }

    /// An outline under a transform that does not scale evenly, as the
    /// filled shape it covers: stroked, dashes first, before the transform,
    /// as resvg strokes it, finely enough for a micrometre on the page.
    fn outline(
        &mut self,
        data: &tiny_skia_path::Path,
        stroke: &usvg::Stroke,
        paint: Paint,
        at: Affine,
    ) -> Result<Option<Item>, SceneErrorCode> {
        let mut properties = stroke.to_tiny_skia();
        let resolution = PathStroker::compute_resolution_scale(&at.to_tiny_skia());
        let dashed = match properties.dash.take() {
            Some(dash) => data.dash(&dash, resolution),
            None => Some(data.clone()),
        };
        let Some(outline) = dashed.and_then(|path| path.stroke(&properties, resolution)) else {
            return Ok(None);
        };
        Ok(Some(Item::Shape(Shape {
            bounds: self.bounds,
            geometry: Geometry::Path {
                commands: self.commands(&outline, at)?,
                fill_rule: FillRule::Nonzero,
            },
            fill: Some(paint),
            stroke: None,
            alpha: self.alpha,
        })))
    }

    /// A paint on the page, `None` for one the scene leaves out (a pattern)
    /// or that paints nothing (a gradient whose transform has no inverse, as
    /// resvg skips it).
    fn paint(
        &mut self,
        paint: &usvg::Paint,
        opacity: f32,
        at: Affine,
    ) -> Result<Option<Paint>, SceneErrorCode> {
        let out_of_range = SceneErrorCode::OutOfRange;
        Ok(match paint {
            usvg::Paint::Color(colour) => Some(Paint::Solid {
                colour: Colour {
                    rgba: [colour.red, colour.green, colour.blue, alpha_byte(opacity)],
                    spot: None,
                },
            }),
            usvg::Paint::LinearGradient(gradient) => {
                let map = at.then(Affine::of(gradient.transform()));
                let determinant = map.determinant();
                if determinant == 0.0 || !determinant.is_finite() {
                    return Ok(None);
                }
                let (x1, y1) = (f64::from(gradient.x1()), f64::from(gradient.y1()));
                let (dx, dy) = (f64::from(gradient.x2()) - x1, f64::from(gradient.y2()) - y1);
                let (sx, sy) = map.apply(x1, y1);
                // The offset is the projection onto the gradient's vector in
                // its own space. On the page it changes along the vector `w`
                // that the inverse transpose of the map takes that vector to,
                // so it is 1000 at `start + w |d|^2 / |w|^2`, `d` being the
                // gradient's own vector.
                let w = (
                    (map.d * dx - map.b * dy) / determinant,
                    (-map.c * dx + map.a * dy) / determinant,
                );
                let along = dx * dx + dy * dy;
                let across = w.0 * w.0 + w.1 * w.1;
                let (ex, ey) = if along == 0.0 || across == 0.0 {
                    (sx, sy)
                } else {
                    (sx + w.0 * along / across, sy + w.1 * along / across)
                };
                Some(Paint::Axial {
                    start: point(sx, sy).ok_or(out_of_range)?,
                    end: point(ex, ey).ok_or(out_of_range)?,
                    stops: stops(gradient.stops(), opacity),
                    spread: spread(gradient.spread_method()),
                })
            }
            usvg::Paint::RadialGradient(gradient) => {
                let map = at.then(Affine::of(gradient.transform()));
                let determinant = map.determinant();
                if determinant == 0.0 || !determinant.is_finite() {
                    return Ok(None);
                }
                let radius = f64::from(gradient.r().get());
                let (cx, cy) = map.apply(f64::from(gradient.cx()), f64::from(gradient.cy()));
                let (fx, fy) = map.apply(f64::from(gradient.fx()), f64::from(gradient.fy()));
                let (rx, ry) = (map.vector(radius, 0.0), map.vector(0.0, radius));
                Some(Paint::Elliptical {
                    centre: point(cx, cy).ok_or(out_of_range)?,
                    radius_x: point(rx.0, rx.1).ok_or(out_of_range)?,
                    radius_y: point(ry.0, ry.1).ok_or(out_of_range)?,
                    focus: point(fx, fy).ok_or(out_of_range)?,
                    stops: stops(gradient.stops(), opacity),
                    spread: spread(gradient.spread_method()),
                })
            }
            usvg::Paint::Pattern(_) => {
                self.leave_out(SvgPart::Pattern);
                None
            }
        })
    }

    /// An image the SVG embeds: a PNG or a JPEG as an [`Image`] of the
    /// embedded bytes, stretched over the rectangle the SVG gives it, or an
    /// SVG drawn from its own tree.
    fn image(&mut self, image: &usvg::Image, at: Affine) -> Result<Vec<Item>, SceneErrorCode> {
        if !image.is_visible() {
            return Ok(Vec::new());
        }
        let (bytes, media_type) = match image.kind() {
            usvg::ImageKind::SVG(tree) => return self.group(tree.root(), at),
            usvg::ImageKind::PNG(bytes) => (bytes, "image/png"),
            usvg::ImageKind::JPEG(bytes) => (bytes, "image/jpeg"),
            usvg::ImageKind::GIF(_) | usvg::ImageKind::WEBP(_) => {
                self.leave_out(SvgPart::Image);
                return Ok(Vec::new());
            }
        };
        // An image counts as one command.
        self.count(1)?;
        let (resource, pixels) = self.media.embed(bytes, media_type)?;
        let out_of_range = SceneErrorCode::OutOfRange;
        let source = source_rect([
            0,
            0,
            u64::from(pixels.width) * 1000,
            u64::from(pixels.height) * 1000,
        ])
        .ok_or(out_of_range)?;
        // The image's frame in the SVG, which usvg sizes from the image's
        // header, as the scene does, and its group's transform places.
        let size = image.size();
        let (width, height) = (f64::from(size.width()), f64::from(size.height()));
        let item = |target: Rect| {
            Item::Image(Image {
                bounds: target,
                resource,
                pixels,
                source,
                target,
                fit: Fit::Stretch,
                hint: None,
                alpha: self.alpha,
            })
        };
        // An upright image, neither turned, skewed nor mirrored: its
        // rectangle on the page.
        if at.b == 0.0 && at.c == 0.0 && at.a > 0.0 && at.d > 0.0 {
            let target = Rect {
                x: coordinate(at.e).ok_or(out_of_range)?,
                y: coordinate(at.f).ok_or(out_of_range)?,
                width: coordinate(at.a * width).ok_or(out_of_range)?,
                height: coordinate(at.d * height).ok_or(out_of_range)?,
            };
            return Ok(vec![item(target)]);
        }
        // Otherwise its rectangle along its own axes, which a matrix of
        // ratios turns, skews or mirrors onto the page.
        let across = (at.a * at.a + at.b * at.b).sqrt();
        let down = (at.c * at.c + at.d * at.d).sqrt();
        if !(across > 0.0 && down > 0.0) {
            return Ok(Vec::new());
        }
        let target = Rect {
            x: 0.0,
            y: 0.0,
            width: coordinate(width * across).ok_or(out_of_range)?,
            height: coordinate(height * down).ok_or(out_of_range)?,
        };
        Ok(vec![Item::Group(Group {
            element: None,
            locked: false,
            transform: Some(Transform::Matrix {
                a: ratio(at.a / across),
                b: ratio(at.b / across),
                c: ratio(at.c / down),
                d: ratio(at.d / down),
                e: coordinate(at.e).ok_or(out_of_range)?,
                f: coordinate(at.f).ok_or(out_of_range)?,
            }),
            clip: None,
            code: None,
            opacity: None,
            items: vec![item(target)],
        })])
    }

    /// A clip path as a [`Clip`] on the page, as resvg applies it
    /// (`clip.rs`): its shapes in its own transform, and its own clip path,
    /// if any, in the group's.
    fn clip(&mut self, clip: &usvg::ClipPath, at: Affine) -> Result<Clip, SceneErrorCode> {
        let own = self.clip_shapes(clip.root(), at.then(Affine::of(clip.transform())))?;
        Ok(match clip.clip_path() {
            None => own,
            Some(inner) => Clip::Intersection {
                clips: vec![own, self.clip(inner, at)?],
            },
        })
    }

    /// The shapes of a clip path's group: one [`Clip`], or their union.
    fn clip_shapes(&mut self, group: &usvg::Group, at: Affine) -> Result<Clip, SceneErrorCode> {
        let mut clips = Vec::new();
        for node in group.children() {
            match node {
                // A shape of a clip path keeps what its fill would cover, by
                // its `clip-rule`; one without a fill keeps nothing.
                usvg::Node::Path(path) => {
                    if let Some(fill) = path.fill().filter(|_| path.is_visible()) {
                        clips.push(Clip::Path {
                            commands: self.commands(path.data(), at)?,
                            fill_rule: match fill.rule() {
                                usvg::FillRule::NonZero => FillRule::Nonzero,
                                usvg::FillRule::EvenOdd => FillRule::Evenodd,
                            },
                        });
                    }
                }
                usvg::Node::Group(inner) => {
                    let inner_at = at.then(Affine::of(inner.transform()));
                    let shapes = self.clip_shapes(inner, inner_at)?;
                    match inner.clip_path() {
                        Some(clip) => clips.push(Clip::Intersection {
                            clips: vec![shapes, self.clip(clip, inner_at)?],
                        }),
                        None => match shapes {
                            Clip::Union { clips: shapes } => clips.extend(shapes),
                            shape => clips.push(shape),
                        },
                    }
                }
                usvg::Node::Text(_) => self.leave_out(SvgPart::Text),
                usvg::Node::Image(_) => {}
            }
        }
        Ok(if clips.len() == 1 {
            clips.remove(0)
        } else {
            Clip::Union { clips }
        })
    }
}

/// A gradient's stops, each colour's alpha its opacity times the paint's, as
/// resvg rounds it.
fn stops(stops: &[usvg::Stop], opacity: f32) -> Vec<Stop> {
    stops
        .iter()
        .map(|stop| {
            let colour = stop.color();
            // `round` of an offset from 0 to 1, times 1000.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let offset = (f64::from(stop.offset().get()) * 1000.0).round() as u16;
            Stop {
                offset: offset.min(1000),
                colour: Colour {
                    rgba: [
                        colour.red,
                        colour.green,
                        colour.blue,
                        alpha_byte(stop.opacity().get() * opacity),
                    ],
                    spot: None,
                },
            }
        })
        .collect()
}

fn spread(method: usvg::SpreadMethod) -> Spread {
    match method {
        usvg::SpreadMethod::Pad => Spread::Pad,
        usvg::SpreadMethod::Reflect => Spread::Reflect,
        usvg::SpreadMethod::Repeat => Spread::Repeat,
    }
}

/// Multiplies a group's opacity into its items when they are one shape
/// painted once, its fill or its outline, which draws the same as
/// compositing the group at that opacity. Whether it did.
fn fold(items: &mut [Item], opacity: u16) -> bool {
    let [Item::Shape(shape)] = items else {
        return false;
    };
    let paint = match (&mut shape.fill, &mut shape.stroke) {
        (Some(fill), None) => fill,
        (None, Some(stroke)) => &mut stroke.paint,
        _ => return false,
    };
    let colours: Vec<&mut Colour> = match paint {
        Paint::Solid { colour } => vec![colour],
        Paint::Axial { stops, .. } | Paint::Elliptical { stops, .. } => {
            stops.iter_mut().map(|stop| &mut stop.colour).collect()
        }
        _ => return false,
    };
    for colour in colours {
        let alpha = u32::from(colour.rgba[3]) * u32::from(opacity);
        colour.rgba[3] = u8::try_from((alpha + 500) / 1000).unwrap_or(u8::MAX);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{Affine, alpha_byte, ratio};

    #[test]
    fn affine_maps_compose_inner_first() {
        let scale = Affine {
            a: 2.0,
            b: 0.0,
            c: 0.0,
            d: 2.0,
            e: 10.0,
            f: 20.0,
        };
        let turn = Affine {
            a: 0.0,
            b: 1.0,
            c: -1.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        };
        // Turned a quarter clockwise on the page, then scaled and moved.
        assert_eq!(scale.then(turn).apply(1.0, 0.0), (10.0, 22.0));
        assert_eq!(scale.then(turn).even_scale(), Some(2.0));
        let squash = Affine { d: 1.0, ..scale };
        assert_eq!(squash.even_scale(), None);
        let skew = Affine { c: 1.0, ..scale };
        assert_eq!(skew.even_scale(), None);
    }

    #[test]
    fn opacities_round_as_resvg_rounds_them() {
        assert_eq!(alpha_byte(0.5), 128);
        assert_eq!(alpha_byte(1.0), 255);
        assert_eq!(alpha_byte(0.0), 0);
        assert_eq!(ratio(0.123_456_789_49), 0.123_456_789);
        assert_eq!(ratio(-1.0 / 3.0), -0.333_333_333);
    }
}
