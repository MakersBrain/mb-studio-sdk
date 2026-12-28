// SPDX-License-Identifier: AGPL-3.0-or-later
//! The scene builder: one page of a v6 document, read through one output
//! profile, walked in paint order into a [`PageScene`].

use std::collections::HashMap;

use crate::model::generated::{
    Bounds, ColorRef, Constraints, Dither as DocumentDither, Element, ElementFillRule, ElementFit,
    ElementOverflow, ImageCrop, OutputProfile, Page, PageTrimShape, Paint as DocumentPaint,
    PaintPattern, PathCommand as DocumentCommand, PathGenerator, RasterHint as DocumentHint,
    Stroke as DocumentStroke, StrokeCap, StrokeDash, StrokeJoin, StudioDocument, SwatchSpotRole,
    Transform as DocumentTransform,
};

use super::error::{SceneError, SceneErrorCode};
use super::types::{
    Cap, Clip, Colour, Crop, Dither, FillRule, Fit, Geometry, Group, Image, Item, Join, PageScene,
    Paint, PathCommand, Pattern, Point, RasterHint, Rect, Shape, Size, Spot, SpotRole, Stop,
    Stroke, Transform, Trim,
};
use super::{MAX_COORDINATE, MAX_PLACEMENTS, SceneOptions};

/// The dashes of a `dashed` outline, in micrometres: 3 mm on, 2 mm off, as
/// the canvas (`element-style.ts`, `strokeDashArray`) and the projection's
/// drawings (`project/drawing.rs`) draw them.
const DASHED: [f64; 2] = [3_000.0, 2_000.0];
/// The dashes of a `dotted` outline: 0.6 mm on, 1.4 mm off.
const DOTTED: [f64; 2] = [600.0, 1_400.0];

/// The scene of the page whose id is `page`, through `profile`, and what it
/// does not draw yet: with `partial`, each element the scene does not draw
/// yet keeps its empty group and is listed; without it, the first such
/// element refuses the page.
pub(super) fn build(
    document: &StudioDocument,
    page: &str,
    profile: &OutputProfile,
    options: &SceneOptions<'_>,
    partial: bool,
) -> Result<(PageScene, Vec<SceneError>), SceneError> {
    let (page_index, page) = document
        .pages
        .iter()
        .enumerate()
        .find(|(_, candidate)| candidate.id.as_str() == page)
        .ok_or(SceneError::new(SceneErrorCode::UnknownPage))?;
    let at_page = |code| SceneError {
        page: Some(page_index),
        ..SceneError::new(code)
    };
    if !printable_bounds_fit(profile, page) {
        return Err(at_page(SceneErrorCode::PrintableBounds));
    }
    let out_of_range = at_page(SceneErrorCode::OutOfRange);
    let dpi = match profile.dpi {
        Some(dpi) => Some(
            u16::try_from(dpi)
                .ok()
                .filter(|dpi| *dpi > 0)
                .ok_or(out_of_range)?,
        ),
        None => options.dpi.filter(|dpi| *dpi > 0),
    };
    let size = Size {
        width: micrometres(page.size.width.0.get()).ok_or(out_of_range)?,
        height: micrometres(page.size.height.0.get()).ok_or(out_of_range)?,
    };
    let trim = match &page.trim {
        Some(trim) if trim.shape == PageTrimShape::Round => Trim::Round,
        Some(trim) => Trim::Rectangle {
            corner_radius: micrometres(trim.corner_radius.0.max(0)).ok_or(out_of_range)?,
        },
        None => Trim::Rectangle { corner_radius: 0.0 },
    };
    let bleed = micrometres(page.bleed.0.max(0)).ok_or(out_of_range)?;
    let mut builder = Builder::new(document, page, page_index, partial);
    let background = page
        .background
        .as_ref()
        .map(|paint| builder.paint(paint, None))
        .transpose()?;
    let items = builder.items()?;
    let scene = PageScene {
        size,
        trim,
        bleed,
        dpi,
        background,
        items,
    };
    Ok((scene, builder.pending))
}

/// Whether the profile's `media.printableBounds`, if it has any, start at or
/// right of and below the page's origin and end within the page, as rule 11
/// of `schema/studio-v6.md` reads them.
fn printable_bounds_fit(profile: &OutputProfile, page: &Page) -> bool {
    let Some(bounds) = profile
        .media
        .as_ref()
        .and_then(|media| media.printable_bounds.as_ref())
    else {
        return true;
    };
    inside(bounds, page.size.width.0.get(), page.size.height.0.get())
}

fn inside(bounds: &Bounds, width: u64, height: u64) -> bool {
    let right = u64::try_from(bounds.x.0)
        .ok()
        .and_then(|x| x.checked_add(bounds.width.0.get()));
    let bottom = u64::try_from(bounds.y.0)
        .ok()
        .and_then(|y| y.checked_add(bounds.height.0.get()));
    right.is_some_and(|right| right <= width) && bottom.is_some_and(|bottom| bottom <= height)
}

/// Whole micrometres of the document as the scene holds them, which an
/// `f64` holds exactly within [`MAX_COORDINATE`]: `None` past it (see
/// [`coordinate`]). The schema bounds every length to plus or minus 10^8 µm,
/// so only a document it refuses can be past it.
#[allow(clippy::cast_precision_loss)]
fn micrometres(value: impl Into<i128>) -> Option<f64> {
    coordinate(value.into() as f64)
}

/// A permille value of the document as the scene holds it, within 0 to
/// 1000.
fn permille(value: i64) -> u16 {
    u16::try_from(value.clamp(0, 1000)).unwrap_or(1000)
}

/// [`permille`] of an unsigned value.
fn permille_u(value: u64) -> u16 {
    u16::try_from(value.min(1000)).unwrap_or(1000)
}

/// The fields every element has, whatever its kind.
struct Common<'e> {
    id: &'e str,
    transform: &'e DocumentTransform,
    visible: bool,
    locked: bool,
    opacity: i64,
    constraints: Option<&'e Constraints>,
}

fn common(element: &Element) -> Common<'_> {
    match element {
        Element::Text {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Image {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Svg {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Line {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Rectangle {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Ellipse {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Triangle {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Polygon {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Star {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Path {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Barcode {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::QrCode {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        }
        | Element::Group {
            id,
            transform,
            visible,
            locked,
            opacity,
            constraints,
            ..
        } => Common {
            id,
            transform,
            visible: *visible,
            locked: *locked,
            opacity: opacity.0,
            constraints: constraints.as_ref(),
        },
    }
}

/// One page being built.
struct Builder<'d> {
    document: &'d StudioDocument,
    page: &'d Page,
    page_index: usize,
    /// The group that lists each element of the page among its children,
    /// the first one when two do, which `validate` refuses (rule 3).
    parents: HashMap<&'d str, &'d str>,
    /// The page's elements by id, the first of each id.
    elements: HashMap<&'d str, &'d Element>,
    /// The page's zones by id, as indices in its `zones`, the first of each
    /// id.
    zones: HashMap<&'d str, usize>,
    /// For each zone, the zones whose `cloneOf` names it.
    cloned_by: Vec<Vec<usize>>,
    /// For each zone, once an element in it needs them, the origins it is
    /// drawn from: its own, then those of every zone whose chain of
    /// `cloneOf` leads to it, in the page's order of zones.
    origins: Vec<Option<Vec<[i64; 2]>>>,
    /// The element groups the scene holds so far, at most
    /// [`MAX_PLACEMENTS`].
    placed: usize,
    partial: bool,
    /// What the scene does not draw yet, one entry per element.
    pending: Vec<SceneError>,
}

impl<'d> Builder<'d> {
    fn new(document: &'d StudioDocument, page: &'d Page, page_index: usize, partial: bool) -> Self {
        let mut parents = HashMap::new();
        let mut elements = HashMap::new();
        for element in &page.elements {
            elements.entry(common(element).id).or_insert(element);
            if let Element::Group { id, children, .. } = element {
                for child in children {
                    parents.entry(child.as_str()).or_insert(id.as_str());
                }
            }
        }
        let mut zones = HashMap::new();
        for (index, zone) in page.zones.iter().enumerate() {
            zones.entry(zone.id.as_str()).or_insert(index);
        }
        let mut cloned_by = vec![Vec::new(); page.zones.len()];
        for (index, zone) in page.zones.iter().enumerate() {
            if let Some(source) = zone.clone_of.as_ref().and_then(|id| zones.get(id.as_str())) {
                cloned_by[*source].push(index);
            }
        }
        Self {
            document,
            page,
            page_index,
            parents,
            elements,
            zones,
            cloned_by,
            origins: vec![None; page.zones.len()],
            placed: 0,
            partial,
            pending: Vec::new(),
        }
    }

    fn error(&self, code: SceneErrorCode, element: Option<usize>) -> SceneError {
        SceneError {
            code,
            page: Some(self.page_index),
            element,
        }
    }

    /// The groups that enclose an element, innermost first. Bounded by the
    /// number of elements, so that a cycle of groups, which `validate`
    /// refuses (rule 3), ends.
    fn ancestors(&self, own: &Common<'d>) -> Vec<Common<'d>> {
        let mut chain = Vec::new();
        let mut current = own.id;
        for _ in 0..self.page.elements.len() {
            let Some(group) = self
                .parents
                .get(current)
                .and_then(|id| self.elements.get(id))
            else {
                break;
            };
            let group = common(group);
            current = group.id;
            chain.push(group);
        }
        chain
    }

    /// Every item of the page, in paint order: one group per element the
    /// page draws, and one more per zone that clones the element's zone.
    fn items(&mut self) -> Result<Vec<Item>, SceneError> {
        let mut items = Vec::new();
        for (index, element) in self.page.elements.iter().enumerate() {
            // A group draws nothing of its own: its children, placed on the
            // page, are elements of the page in their own place in paint
            // order, which need not be next to each other (W2).
            if matches!(element, Element::Group { .. }) {
                continue;
            }
            let own = common(element);
            let ancestors = self.ancestors(&own);
            // A hidden group hides its children and a locked one locks them
            // (`project.rs`, `effective`).
            if !own.visible || ancestors.iter().any(|group| !group.visible) {
                continue;
            }
            let locked = own.locked || ancestors.iter().any(|group| group.locked);
            // The element's opacity times each of its groups', innermost
            // first, each product truncated to a whole permille, as v5
            // multiplies them (`v5/render.rs`, `effective_opacity`), so that
            // the dots backend blends what v5 blends (decision 9).
            let alpha = ancestors
                .iter()
                .fold(own.opacity.clamp(0, 1000), |alpha, group| {
                    alpha * group.opacity.clamp(0, 1000) / 1000
                });
            let alpha = permille(alpha);
            for origin in self.placements(index, &own, &ancestors)? {
                let group = self.element(index, element, &own, origin, alpha, locked)?;
                items.push(Item::Group(group));
            }
        }
        Ok(items)
    }

    /// The origins an element is drawn from: the page's, or its zone's and
    /// then each zone's that clones it, in the page's order of zones, as v5
    /// draws an element again in every zone whose `cloneOf` leads to its own
    /// (`v5/render.rs`, `zone_clones`). An element without a zone of its own
    /// takes its nearest group's. Refused once the page would hold more than
    /// [`MAX_PLACEMENTS`] element groups.
    fn placements(
        &mut self,
        index: usize,
        own: &Common<'d>,
        ancestors: &[Common<'d>],
    ) -> Result<Vec<[i64; 2]>, SceneError> {
        let zone = std::iter::once(own)
            .chain(ancestors)
            .find_map(|item| item.constraints.and_then(|c| c.zone.as_ref()));
        let source = match zone {
            None => None,
            Some(zone) => Some(
                *self
                    .zones
                    .get(zone.as_str())
                    .ok_or(self.error(SceneErrorCode::Reference, Some(index)))?,
            ),
        };
        let count = source.map_or(1, |source| self.zone_origins(source).len());
        if self.placed + count > MAX_PLACEMENTS {
            return Err(self.error(SceneErrorCode::Limit, Some(index)));
        }
        self.placed += count;
        Ok(match source {
            None => vec![[0, 0]],
            Some(source) => self.zone_origins(source).to_vec(),
        })
    }

    /// The origins of a zone and of the zones that clone it, worked out once
    /// per zone: every zone the reversed `cloneOf` links reach from it, each
    /// once, so that a loop of clones, which `validate` refuses (rule 3),
    /// ends.
    fn zone_origins(&mut self, source: usize) -> &[[i64; 2]] {
        let zones = &self.page.zones;
        let cloned_by = &self.cloned_by;
        self.origins[source].get_or_insert_with(|| {
            let mut seen = vec![false; zones.len()];
            seen[source] = true;
            let mut clones = Vec::new();
            let mut stack = vec![source];
            while let Some(zone) = stack.pop() {
                for &clone in &cloned_by[zone] {
                    if !seen[clone] {
                        seen[clone] = true;
                        clones.push(clone);
                        stack.push(clone);
                    }
                }
            }
            clones.sort_unstable();
            std::iter::once(source)
                .chain(clones)
                .map(|zone| [zones[zone].bounds.x.0, zones[zone].bounds.y.0])
                .collect()
        })
    }

    /// The group that draws one element from `origin`: its items in its box,
    /// turned about the box's centre by its rotation.
    fn element(
        &mut self,
        index: usize,
        element: &'d Element,
        own: &Common<'d>,
        origin: [i64; 2],
        alpha: u16,
        locked: bool,
    ) -> Result<Group, SceneError> {
        let out_of_range = self.error(SceneErrorCode::OutOfRange, Some(index));
        let transform = own.transform;
        let bounds = Rect {
            x: micrometres(i128::from(origin[0]) + i128::from(transform.x.0))
                .ok_or(out_of_range)?,
            y: micrometres(i128::from(origin[1]) + i128::from(transform.y.0))
                .ok_or(out_of_range)?,
            width: micrometres(transform.width.0.get()).ok_or(out_of_range)?,
            height: micrometres(transform.height.0.get()).ok_or(out_of_range)?,
        };
        let millidegrees = transform.rotation.0.rem_euclid(360_000);
        let mut group = Group {
            element: Some(index),
            locked,
            transform: match millidegrees {
                0 => None,
                _ => {
                    let centre = bounds.centre();
                    Some(Transform::Rotate {
                        millidegrees,
                        centre: point(centre.x, centre.y).ok_or(out_of_range)?,
                    })
                }
            },
            clip: None,
            items: Vec::new(),
        };
        let at = Some(index);
        group.items = match element {
            Element::Rectangle {
                corner_radius,
                fill,
                stroke,
                ..
            } => {
                let geometry = Geometry::Rect {
                    radius: micrometres(corner_radius.0.max(0)).ok_or(out_of_range)?,
                };
                vec![self.shape(bounds, geometry, fill.as_ref(), stroke.as_ref(), alpha, at)?]
            }
            Element::Ellipse { fill, stroke, .. } => {
                vec![self.shape(
                    bounds,
                    Geometry::Ellipse,
                    fill.as_ref(),
                    stroke.as_ref(),
                    alpha,
                    at,
                )?]
            }
            Element::Triangle { fill, stroke, .. } => {
                vec![self.shape(
                    bounds,
                    Geometry::Triangle,
                    fill.as_ref(),
                    stroke.as_ref(),
                    alpha,
                    at,
                )?]
            }
            // The segment across the middle of the box, as E3-52 writes every
            // line the editor edits, in a box of no height. Story E4-05 reads
            // an older line whose box has a height (decision 4).
            Element::Line { stroke, .. } => {
                let middle = bounds.y + bounds.height / 2.0;
                let geometry = Geometry::Line {
                    from: point(bounds.x, middle).ok_or(out_of_range)?,
                    to: point(bounds.x + bounds.width, middle).ok_or(out_of_range)?,
                };
                vec![self.shape(bounds, geometry, None, Some(stroke), alpha, at)?]
            }
            Element::Path {
                commands,
                fill_rule,
                generator,
                fill,
                stroke,
                ..
            } => self.path(
                bounds,
                commands,
                *fill_rule,
                generator.as_ref(),
                fill.as_ref(),
                stroke.as_ref(),
                alpha,
                at,
            )?,
            Element::Image {
                resource,
                fit,
                crop,
                raster_hint,
                ..
            } => {
                if !self
                    .document
                    .resources
                    .iter()
                    .any(|candidate| candidate.sha256 == *resource)
                {
                    return Err(self.error(SceneErrorCode::Reference, at));
                }
                vec![Item::Image(Image {
                    bounds,
                    resource: resource.to_string(),
                    fit: match fit {
                        ElementFit::Contain => Fit::Contain,
                        ElementFit::Cover => Fit::Cover,
                        ElementFit::Stretch => Fit::Stretch,
                    },
                    crop: crop.as_ref().map(scene_crop),
                    hint: raster_hint.as_ref().map(scene_hint),
                    alpha,
                })]
            }
            Element::Polygon { .. } | Element::Star { .. } => {
                self.pending(index, SceneErrorCode::ShapePending)?
            }
            Element::Svg { .. } => self.pending(index, SceneErrorCode::SvgPending)?,
            Element::Barcode { .. } | Element::QrCode { .. } => {
                self.pending(index, SceneErrorCode::CodePending)?
            }
            Element::Text { path: Some(_), .. } => {
                self.pending(index, SceneErrorCode::TextPathPending)?
            }
            Element::Text { overflow, .. } => {
                // Lines that overflow a `clip` frame are drawn clipped to it
                // (story E4-10).
                if *overflow == ElementOverflow::Clip {
                    group.clip = Some(Clip::Rect(bounds));
                }
                self.pending(index, SceneErrorCode::TextPending)?
            }
            // Never reached: `items` skips groups, which draw nothing.
            Element::Group { .. } => Vec::new(),
        };
        Ok(group)
    }

    /// An element the scene does not draw yet: listed once, with its group
    /// left empty, when building a partial scene; otherwise the page's error.
    fn pending(&mut self, index: usize, code: SceneErrorCode) -> Result<Vec<Item>, SceneError> {
        let error = self.error(code, Some(index));
        if !self.partial {
            return Err(error);
        }
        // An element's placements are built one after another, so a zone's
        // clone of it finds it last.
        if self.pending.last() != Some(&error) {
            self.pending.push(error);
        }
        Ok(Vec::new())
    }

    fn shape(
        &self,
        bounds: Rect,
        geometry: Geometry,
        fill: Option<&DocumentPaint>,
        stroke: Option<&DocumentStroke>,
        alpha: u16,
        at: Option<usize>,
    ) -> Result<Item, SceneError> {
        Ok(Item::Shape(Shape {
            bounds,
            geometry,
            fill: fill.map(|paint| self.paint(paint, at)).transpose()?,
            stroke: stroke.map(|stroke| self.stroke(stroke, at)).transpose()?,
            alpha,
        }))
    }

    /// A path's shapes: one, or, for a 3D box whose faces have their own
    /// fills (`faceFills`), as the canvas draws it (`ElementLayer.svelte`):
    /// one shape per face that has a fill, with that fill and no outline,
    /// and then the whole path, every face, with the outline and no fill.
    /// The path's own fill is not drawn.
    #[allow(clippy::too_many_arguments)]
    fn path(
        &self,
        bounds: Rect,
        commands: &[DocumentCommand],
        fill_rule: ElementFillRule,
        generator: Option<&PathGenerator>,
        fill: Option<&DocumentPaint>,
        stroke: Option<&DocumentStroke>,
        alpha: u16,
        at: Option<usize>,
    ) -> Result<Vec<Item>, SceneError> {
        let commands =
            path_commands(commands, bounds).ok_or(self.error(SceneErrorCode::OutOfRange, at))?;
        let fill_rule = match fill_rule {
            ElementFillRule::Nonzero => FillRule::Nonzero,
            ElementFillRule::Evenodd => FillRule::Evenodd,
        };
        let face_fills = match generator {
            Some(PathGenerator::Box3d { face_fills, .. }) if !face_fills.is_empty() => face_fills,
            _ => {
                let geometry = Geometry::Path {
                    commands,
                    fill_rule,
                };
                return Ok(vec![self.shape(bounds, geometry, fill, stroke, alpha, at)?]);
            }
        };
        let mut shapes = Vec::new();
        for (face, colour) in subpaths(&commands).into_iter().zip(face_fills) {
            shapes.push(Item::Shape(Shape {
                bounds,
                geometry: Geometry::Path {
                    commands: face.to_vec(),
                    fill_rule: FillRule::Nonzero,
                },
                fill: Some(Paint::Solid {
                    colour: self.colour(colour, at)?,
                }),
                stroke: None,
                alpha,
            }));
        }
        let geometry = Geometry::Path {
            commands,
            fill_rule,
        };
        shapes.push(self.shape(bounds, geometry, None, stroke, alpha, at)?);
        Ok(shapes)
    }

    fn stroke(&self, stroke: &DocumentStroke, at: Option<usize>) -> Result<Stroke, SceneError> {
        Ok(Stroke {
            paint: self.paint(&stroke.paint, at)?,
            width: micrometres(stroke.width.0.max(0))
                .ok_or(self.error(SceneErrorCode::OutOfRange, at))?,
            dash: match stroke.dash {
                StrokeDash::Solid => Vec::new(),
                StrokeDash::Dashed => DASHED.to_vec(),
                StrokeDash::Dotted => DOTTED.to_vec(),
            },
            cap: match stroke.cap {
                StrokeCap::Butt => Cap::Butt,
                StrokeCap::Round => Cap::Round,
                StrokeCap::Square => Cap::Square,
            },
            join: match stroke.join {
                StrokeJoin::Miter => Join::Miter,
                StrokeJoin::Round => Join::Round,
                StrokeJoin::Bevel => Join::Bevel,
            },
        })
    }

    /// A paint with its colours resolved; a gradient's angle and stops, and
    /// a pattern's tile and scale, as the document writes them.
    fn paint(&self, paint: &DocumentPaint, at: Option<usize>) -> Result<Paint, SceneError> {
        Ok(match paint {
            DocumentPaint::Solid { color } => Paint::Solid {
                colour: self.colour(color, at)?,
            },
            DocumentPaint::Linear { angle, stops } => Paint::Linear {
                angle: angle.0,
                stops: self.stops(stops, at)?,
            },
            // A radial gradient has no angle: the schema keeps it for linear
            // ones only.
            DocumentPaint::Radial { stops, .. } => Paint::Radial {
                stops: self.stops(stops, at)?,
            },
            DocumentPaint::Pattern {
                background,
                foreground,
                pattern,
                scale,
            } => Paint::Pattern {
                pattern: match pattern {
                    PaintPattern::Dots => Pattern::Dots,
                    PaintPattern::Diagonal => Pattern::Diagonal,
                    PaintPattern::Grid => Pattern::Grid,
                },
                foreground: self.colour(foreground, at)?,
                background: self.colour(background, at)?,
                scale: scale.get(),
            },
        })
    }

    fn stops(
        &self,
        stops: &[crate::model::generated::GradientStop],
        at: Option<usize>,
    ) -> Result<Vec<Stop>, SceneError> {
        stops
            .iter()
            .map(|stop| {
                Ok(Stop {
                    offset: permille(stop.offset.0),
                    colour: self.colour(&stop.color, at)?,
                })
            })
            .collect()
    }

    /// A colour as the projection resolves it (`project.rs`, `colour`): a
    /// swatch reference becomes the swatch's colour, which keeps the
    /// swatch's spot channel; a literal keeps its alpha, which the
    /// projection drops.
    fn colour(&self, colour: &ColorRef, at: Option<usize>) -> Result<Colour, SceneError> {
        let out_of_range = self.error(SceneErrorCode::OutOfRange, at);
        match colour {
            ColorRef::HexAlpha(hex) => Colour::from_hex(hex.as_str()).ok_or(out_of_range),
            ColorRef::SwatchRef { swatch } => {
                let swatch = self
                    .document
                    .swatches
                    .iter()
                    .find(|candidate| candidate.id == *swatch)
                    .ok_or(self.error(SceneErrorCode::Reference, at))?;
                let colour = Colour::from_hex(swatch.color.as_str()).ok_or(out_of_range)?;
                Ok(Colour {
                    spot: swatch.spot.as_ref().map(|spot| {
                        Box::new(Spot {
                            swatch: swatch.id.to_string(),
                            name: spot.name.to_string(),
                            role: match spot.role {
                                SwatchSpotRole::Ink => SpotRole::Ink,
                                SwatchSpotRole::Cut => SpotRole::Cut,
                                SwatchSpotRole::White => SpotRole::White,
                                SwatchSpotRole::Varnish => SpotRole::Varnish,
                                SwatchSpotRole::Foil => SpotRole::Foil,
                                SwatchSpotRole::Score => SpotRole::Score,
                                SwatchSpotRole::Perforation => SpotRole::Perforation,
                                SwatchSpotRole::Engrave => SpotRole::Engrave,
                            },
                        })
                    }),
                    ..colour
                })
            }
        }
    }
}

/// A path's commands in micrometres: its coordinates are fractions of the
/// element's box (W5), x of its width and y of its height. `None` when a
/// point lies more than [`MAX_COORDINATE`] from the origin.
fn path_commands(commands: &[DocumentCommand], bounds: Rect) -> Option<Vec<PathCommand>> {
    let at = |x: f64, y: f64| point(bounds.x + x * bounds.width, bounds.y + y * bounds.height);
    commands
        .iter()
        .map(|command| {
            Some(match command {
                DocumentCommand::M { values: [x, y] } => PathCommand::MoveTo(at(*x, *y)?),
                DocumentCommand::L { values: [x, y] } => PathCommand::LineTo(at(*x, *y)?),
                DocumentCommand::Q {
                    values: [x1, y1, x, y],
                } => PathCommand::QuadTo(at(*x1, *y1)?, at(*x, *y)?),
                DocumentCommand::C {
                    values: [x1, y1, x2, y2, x, y],
                } => PathCommand::CubicTo(at(*x1, *y1)?, at(*x2, *y2)?, at(*x, *y)?),
                DocumentCommand::Z { .. } => PathCommand::Close,
            })
        })
        .collect()
}

/// A length or a coordinate as the scene holds it, rounded to whole
/// nanometres, so that the scene's JSON form reads back exactly (see the
/// module documentation, "Types"). `None` past [`MAX_COORDINATE`], and for a
/// value that is not a number.
fn coordinate(micrometres: f64) -> Option<f64> {
    let rounded = (micrometres * 1000.0).round() / 1000.0;
    (rounded.abs() <= MAX_COORDINATE).then_some(rounded)
}

/// The point at `x`, `y` as the scene holds it (see [`coordinate`]).
fn point(x: f64, y: f64) -> Option<Point> {
    Some(Point {
        x: coordinate(x)?,
        y: coordinate(y)?,
    })
}

/// A path's subpaths, as the editor's `pathSubpaths` splits them
/// (`project/drawing.rs`, `subpaths`): a new one at each move but a first.
fn subpaths(commands: &[PathCommand]) -> Vec<&[PathCommand]> {
    let mut result = Vec::new();
    let mut start = 0;
    for (index, command) in commands.iter().enumerate() {
        if matches!(command, PathCommand::MoveTo(_)) && index > start {
            result.push(&commands[start..index]);
            start = index;
        }
    }
    if start < commands.len() {
        result.push(&commands[start..]);
    }
    result
}

fn scene_crop(crop: &ImageCrop) -> Crop {
    Crop {
        x: permille(crop.x.0),
        y: permille(crop.y.0),
        width: permille_u(crop.width.get()),
        height: permille_u(crop.height.get()),
    }
}

fn scene_hint(hint: &DocumentHint) -> RasterHint {
    RasterHint {
        dither: hint.dither.map(|dither| match dither {
            DocumentDither::Auto => Dither::Auto,
            DocumentDither::Threshold => Dither::Threshold,
            DocumentDither::Bayer => Dither::Bayer,
            DocumentDither::FloydSteinberg => Dither::FloydSteinberg,
            DocumentDither::Atkinson => Dither::Atkinson,
        }),
        threshold: hint.threshold.map(|threshold| threshold.0),
        invert: hint.invert,
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use super::{PathCommand, Point, inside, permille, subpaths};
    use crate::model::generated::{Bounds, Um, UmPositive};

    fn bounds(x: i64, y: i64, width: u64, height: u64) -> Bounds {
        Bounds {
            x: Um(x),
            y: Um(y),
            width: UmPositive(NonZeroU64::new(width).unwrap()),
            height: UmPositive(NonZeroU64::new(height).unwrap()),
        }
    }

    #[test]
    fn printable_bounds_lie_inside_the_page_or_not() {
        assert!(inside(&bounds(0, 0, 50_000, 30_000), 50_000, 30_000));
        assert!(inside(
            &bounds(2_000, 1_000, 48_000, 29_000),
            50_000,
            30_000
        ));
        assert!(!inside(
            &bounds(2_000, 1_000, 48_001, 29_000),
            50_000,
            30_000
        ));
        assert!(!inside(&bounds(0, 1, 50_000, 30_000), 50_000, 30_000));
        assert!(!inside(&bounds(-1, 0, 100, 100), 50_000, 30_000));
        assert!(!inside(&bounds(1, 0, u64::MAX, 100), u64::MAX, 30_000));
    }

    #[test]
    fn a_path_splits_at_each_move_but_the_first() {
        let at = |x: f64| Point { x, y: 0.0 };
        let commands = [
            PathCommand::LineTo(at(1.0)),
            PathCommand::MoveTo(at(2.0)),
            PathCommand::MoveTo(at(3.0)),
            PathCommand::LineTo(at(4.0)),
            PathCommand::Close,
        ];
        let parts = subpaths(&commands);
        assert_eq!(parts, [&commands[..1], &commands[1..2], &commands[2..]]);
        assert!(subpaths(&[]).is_empty());
    }

    #[test]
    fn permille_values_stay_within_0_and_1000() {
        assert_eq!(permille(-5), 0);
        assert_eq!(permille(640), 640);
        assert_eq!(permille(i64::MAX), 1000);
    }
}
