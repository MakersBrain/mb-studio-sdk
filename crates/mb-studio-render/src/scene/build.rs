// SPDX-License-Identifier: AGPL-3.0-or-later
//! The scene builder: one page of a v6 document, read through one output
//! profile, walked in paint order into a [`PageScene`].

#[cfg(all(feature = "text-layout", mb_studio_forks))]
mod text;

use std::collections::HashMap;

use super::bitmap;
use super::code::{self, Ink, Placed, Refusal};
use super::error::{SceneError, SceneErrorCode};
use super::media::Media;
use super::paint::{self, Layout};
use super::shapes::{self, Corners, fraction};
use super::types::{
    Cap, Clip, Colour, DEFAULT_MITER_LIMIT, Dither, ErrorCorrection, FillRule, Geometry, Group,
    Item, Join, PageScene, Paint, PathCommand, Pattern, Point, RasterHint, Rect, Shape, Size, Spot,
    SpotRole, Spread, Stop, Stroke, Symbology, Transform, Trim,
};
use super::{MAX_COORDINATE, MAX_PLACEMENTS, SceneOptions};
use crate::bitmap::frame::StoryFaces;
use crate::bitmap::{Align, Overflow};
use crate::model::Story;
use crate::model::generated::{
    Bounds, ColorRef, Dither as DocumentDither, Element, ElementErrorCorrection, ElementFillRule,
    ElementOverflow, ElementSymbology, ElementVerticalAlign, FontSource, OutputProfile,
    OutputProfileKind, Page, PageTrimShape, Paint as DocumentPaint, PaintPattern,
    PathCommand as DocumentCommand, PathGenerator, RasterHint as DocumentHint,
    Stroke as DocumentStroke, StrokeCap, StrokeDash, StrokeJoin, StudioDocument, SwatchSpotRole,
    Transform as DocumentTransform,
};

/// The dpi of text in the bitmap face when no profile of the document gives
/// one, the dpi every output without its own is drawn at today: the SDK's
/// for `export` and `measure`, and mb-studio's `DEFAULT_PROFILE_DPI`
/// (decision 20 of the E4 stories).
const BITMAP_DPI: u16 = 300;

/// The dashes of a `dashed` outline, in micrometres: 3 mm on, 2 mm off, as
/// the canvas (`element-style.ts`, `strokeDashArray`) and the projection's
/// drawings (`project/drawing.rs`) draw them.
const DASHED: [f64; 2] = [3_000.0, 2_000.0];
/// The dashes of a `dotted` outline: 0.6 mm on, 1.4 mm off.
const DOTTED: [f64; 2] = [600.0, 1_400.0];

/// The most groups whose opacity reaches an element: its 32 nearest. v5
/// reads no group past the 32nd (`v5/render.rs`, `effective_opacity`), nor
/// does the canvas (mb-studio's `effectiveOpacity`, `model/model.ts`), so the
/// dots backend blends what v5 blends and the canvas shows.
const OPACITY_DEPTH: usize = 32;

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
    let mut builder = Builder::new(document, page, page_index, dpi, partial, options);
    // Laid out in the bleed box it is drawn over, as the canvas lays out a
    // shape's paint in its box (story E4-06).
    let bleed_box = Rect {
        x: -bleed,
        y: -bleed,
        width: size.width + 2.0 * bleed,
        height: size.height + 2.0 * bleed,
    };
    let background = page
        .background
        .as_ref()
        .map(|paint| builder.paint(paint, Layout::Css(bleed_box), None))
        .transpose()?;
    let items = builder.items()?;
    let (embedded, left_out) = builder.media.finish();
    let scene = PageScene {
        size,
        trim,
        bleed,
        dpi,
        background,
        items,
        embedded,
        left_out,
    };
    Ok((scene, builder.pending))
}

/// The dpi at which a scene without one lays text in the bitmap face out,
/// the dpi the canvas shows it at (decision 20 of the E4 stories): the
/// document's default profile's (`defaultOutput`, or else its first
/// profile), else its first `thermal` profile's, the label printer's, else
/// [`BITMAP_DPI`]. A dpi a profile cannot hold (0, or past `u16`) is passed
/// over, as none.
fn bitmap_dpi(document: &StudioDocument) -> u16 {
    let usable = |profile: &OutputProfile| {
        profile
            .dpi
            .and_then(|dpi| u16::try_from(dpi).ok())
            .filter(|dpi| *dpi > 0)
    };
    let default = document
        .default_output
        .as_ref()
        .and_then(|id| document.outputs.iter().find(|profile| profile.id == *id))
        .or_else(|| document.outputs.first());
    default
        .and_then(usable)
        .or_else(|| {
            document
                .outputs
                .iter()
                .find(|profile| profile.kind == OutputProfileKind::Thermal)
                .and_then(usable)
        })
        .unwrap_or(BITMAP_DPI)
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

/// The fields every element has, whatever its kind.
struct Common<'e> {
    id: &'e str,
    transform: &'e DocumentTransform,
    visible: bool,
    locked: bool,
    opacity: i64,
    /// The zone the element names (`constraints.zone`), if any.
    zone: Option<&'e str>,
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
            zone: constraints
                .as_ref()
                .and_then(|constraints| constraints.zone.as_ref())
                .map(|zone| zone.as_str()),
        },
    }
}

/// What an element passes on to the elements it encloses, with what the
/// groups around it pass on to it: whether they show, whether one of them is
/// locked, and the nearest zone, as the projection reads them (`project.rs`,
/// `effective`).
#[derive(Debug, Clone, Copy)]
struct Inherited<'d> {
    visible: bool,
    locked: bool,
    zone: Option<&'d str>,
}

impl<'d> Inherited<'d> {
    /// What the page passes on to the elements at its top.
    const PAGE: Self = Self {
        visible: true,
        locked: false,
        zone: None,
    };

    /// What an element passes on, inside groups that pass on `self`.
    fn within(self, element: &Common<'d>) -> Self {
        Self {
            visible: element.visible && self.visible,
            locked: element.locked || self.locked,
            zone: element.zone.or(self.zone),
        }
    }
}

/// How far [`Builder::inherited`] has got with an element.
#[derive(Debug, Clone, Copy)]
enum Visit<'d> {
    /// Not reached yet.
    New,
    /// On the walk under way, at this place in it.
    Walking(usize),
    /// Worked out.
    Done(Inherited<'d>),
}

/// One page being built.
struct Builder<'d> {
    document: &'d StudioDocument,
    page: &'d Page,
    page_index: usize,
    /// The scene's dpi, on whose dots barcodes and QR codes are laid out.
    dpi: Option<u16>,
    /// The dpi text in the bitmap face is laid out at in a scene without
    /// one ([`bitmap_dpi`]).
    bitmap_dpi: u16,
    /// For each element of the page, by index, the element that encloses it:
    /// the group that lists its id among its children, the first one when two
    /// do, which `validate` refuses (rule 3), or the first element of that
    /// group's id when two elements have it.
    up: Vec<Option<usize>>,
    /// For each element, what it passes on, once an element it encloses has
    /// needed it.
    visits: Vec<Visit<'d>>,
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
    /// The images and placed SVGs read so far, and what the SVGs add.
    media: Media<'d>,
    /// What lays the page's text frames out (story E4-12).
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    text: text::Text<'d>,
    /// The links from an element to the one that encloses it followed so
    /// far, for the test that the work grows with the page's elements.
    #[cfg(test)]
    links: usize,
}

impl<'d> Builder<'d> {
    fn new(
        document: &'d StudioDocument,
        page: &'d Page,
        page_index: usize,
        dpi: Option<u16>,
        partial: bool,
        options: &SceneOptions<'d>,
    ) -> Self {
        let mut parents = HashMap::new();
        let mut first = HashMap::new();
        for (index, element) in page.elements.iter().enumerate() {
            first.entry(common(element).id).or_insert(index);
            if let Element::Group { id, children, .. } = element {
                for child in children {
                    parents.entry(child.as_str()).or_insert(id.as_str());
                }
            }
        }
        let up = page
            .elements
            .iter()
            .map(|element| {
                let group = parents.get(common(element).id)?;
                first.get(group).copied()
            })
            .collect();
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
            dpi,
            bitmap_dpi: bitmap_dpi(document),
            up,
            visits: vec![Visit::New; page.elements.len()],
            zones,
            cloned_by,
            origins: vec![None; page.zones.len()],
            placed: 0,
            partial,
            pending: Vec::new(),
            media: Media::new(document, options.store),
            #[cfg(all(feature = "text-layout", mb_studio_forks))]
            text: text::Text::new(options),
            #[cfg(test)]
            links: 0,
        }
    }

    fn error(&self, code: SceneErrorCode, element: Option<usize>) -> SceneError {
        SceneError {
            page: Some(self.page_index),
            element,
            ..SceneError::new(code)
        }
    }

    /// What the element at `index` passes on to the elements it encloses
    /// (see [`Inherited`]), worked out once per page from what the element
    /// that encloses it passes on, so that each group costs one step however
    /// deep the groups nest. Each group of a cycle of groups, which `validate`
    /// refuses (rule 3), passes on what the whole cycle has, as walking up
    /// from it would find every group of the cycle.
    fn inherited(&mut self, index: usize) -> Inherited<'d> {
        let page = self.page;
        // Up to an element worked out, the top of the page, or a cycle.
        let mut walk = Vec::new();
        let mut next = Some(index);
        let mut above = Inherited::PAGE;
        while let Some(at) = next {
            match self.visits[at] {
                Visit::Done(done) => {
                    above = done;
                    break;
                }
                Visit::Walking(start) => {
                    above = self.cycle(&walk[start..]);
                    walk.truncate(start);
                    break;
                }
                Visit::New => {
                    self.visits[at] = Visit::Walking(walk.len());
                    walk.push(at);
                    next = self.up[at];
                    #[cfg(test)]
                    {
                        self.links += 1;
                    }
                }
            }
        }
        for &at in walk.iter().rev() {
            above = above.within(&common(&page.elements[at]));
            self.visits[at] = Visit::Done(above);
        }
        above
    }

    /// What each group of a cycle passes on, `cycle` listing them as walking
    /// up meets them, each enclosed by the next and the last by the first:
    /// each shows if they all do and is locked if one is, and its zone is the
    /// first that walking up from it meets. Returns what the first passes on.
    fn cycle(&mut self, cycle: &[usize]) -> Inherited<'d> {
        let page = self.page;
        let groups: Vec<Common<'d>> = cycle.iter().map(|&at| common(&page.elements[at])).collect();
        let visible = groups.iter().all(|group| group.visible);
        let locked = groups.iter().any(|group| group.locked);
        // Twice round, from the last group back to the first: the first time
        // finds the zone the last one meets after it, the second gives each
        // group its own.
        let mut zone = None;
        for round in 0..2 {
            for (&at, group) in cycle.iter().zip(&groups).rev() {
                zone = group.zone.or(zone);
                if round == 1 {
                    self.visits[at] = Visit::Done(Inherited {
                        visible,
                        locked,
                        zone,
                    });
                }
            }
        }
        Inherited {
            visible,
            locked,
            zone,
        }
    }

    /// The alpha of the element at `index`: its opacity times each of its
    /// [`OPACITY_DEPTH`] nearest groups', innermost first, each product
    /// truncated to a whole permille, as v5 multiplies them (`v5/render.rs`,
    /// `effective_opacity`) and the canvas does (mb-studio's
    /// `effectiveOpacity`), so that the dots backend blends what v5 blends
    /// (decision 9). A group further out does not reach the element, and a
    /// group met again, in a cycle of groups, which `validate` refuses (rule
    /// 3), ends the walk, as it ends the canvas's.
    fn alpha(&mut self, index: usize, own: &Common<'d>) -> u16 {
        let page = self.page;
        let mut met = [index; OPACITY_DEPTH + 1];
        let mut alpha = own.opacity.clamp(0, 1000);
        let mut next = self.up[index];
        for depth in 1..=OPACITY_DEPTH {
            let Some(at) = next.filter(|at| !met[..depth].contains(at)) else {
                break;
            };
            met[depth] = at;
            alpha = alpha * common(&page.elements[at]).opacity.clamp(0, 1000) / 1000;
            next = self.up[at];
            #[cfg(test)]
            {
                self.links += 1;
            }
        }
        permille(alpha)
    }

    /// Every item of the page, in paint order: one group per element the
    /// page draws, and one more per zone that clones the element's zone.
    fn items(&mut self) -> Result<Vec<Item>, SceneError> {
        let page = self.page;
        let mut items = Vec::new();
        for (index, element) in page.elements.iter().enumerate() {
            // A group draws nothing of its own: its children, placed on the
            // page, are elements of the page in their own place in paint
            // order, which need not be next to each other (W2).
            if matches!(element, Element::Group { .. }) {
                continue;
            }
            let own = common(element);
            let above = match self.up[index] {
                Some(group) => self.inherited(group),
                None => Inherited::PAGE,
            };
            // A hidden group hides its children and a locked one locks them
            // (`project.rs`, `effective`), and an element without a zone of
            // its own takes its nearest group's.
            let Inherited {
                visible,
                locked,
                zone,
            } = above.within(&own);
            if !visible {
                continue;
            }
            let alpha = self.alpha(index, &own);
            for origin in self.placements(index, zone)? {
                let group = self.element(index, element, &own, origin, alpha, locked)?;
                items.push(Item::Group(group));
            }
        }
        Ok(items)
    }

    /// The origins an element is drawn from, `zone` being its own or its
    /// nearest group's: the page's, or the zone's and then each zone's that
    /// clones it, in the page's order of zones, as v5 draws an element again
    /// in every zone whose `cloneOf` leads to its own (`v5/render.rs`,
    /// `zone_clones`). Refused once the page would hold more than
    /// [`MAX_PLACEMENTS`] element groups.
    fn placements(
        &mut self,
        index: usize,
        zone: Option<&str>,
    ) -> Result<Vec<[i64; 2]>, SceneError> {
        let source = match zone {
            None => None,
            Some(zone) => Some(
                *self
                    .zones
                    .get(zone)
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
            code: None,
            opacity: None,
            items: Vec::new(),
        };
        let at = Some(index);
        group.items = match element {
            // The radius at most half the shorter side, as the canvas draws
            // it; one past the bound is refused as any length the scene
            // copies.
            Element::Rectangle {
                corner_radius,
                fill,
                stroke,
                ..
            } => {
                let radius = micrometres(corner_radius.0.max(0)).ok_or(out_of_range)?;
                let geometry = Geometry::Rect {
                    radius: shapes::corner_radius(radius, bounds).ok_or(out_of_range)?,
                };
                self.shape(bounds, geometry, fill.as_ref(), stroke.as_ref(), alpha, at)?
            }
            Element::Ellipse { fill, stroke, .. } => self.shape(
                bounds,
                Geometry::Ellipse,
                fill.as_ref(),
                stroke.as_ref(),
                alpha,
                at,
            )?,
            Element::Triangle { fill, stroke, .. } => self.shape(
                bounds,
                Geometry::Triangle,
                fill.as_ref(),
                stroke.as_ref(),
                alpha,
                at,
            )?,
            Element::Line { stroke, .. } => {
                let geometry = shapes::line(bounds).ok_or(out_of_range)?;
                self.shape(bounds, geometry, None, Some(stroke), alpha, at)?
            }
            Element::Polygon {
                sides,
                rounded,
                random_amount,
                random_seed,
                fill,
                stroke,
                ..
            } => {
                let corners = Corners {
                    star: false,
                    sides: *sides,
                    // A polygon has no inner corners.
                    inner_radius: 0.45,
                    rounded: fraction(rounded.0),
                    random_amount: fraction(random_amount.0),
                    random_seed: random_seed.unwrap_or(1),
                };
                let geometry = shapes::polygon(corners, bounds).ok_or(out_of_range)?;
                self.shape(bounds, geometry, fill.as_ref(), stroke.as_ref(), alpha, at)?
            }
            Element::Star {
                points,
                inner_radius,
                rounded,
                random_amount,
                random_seed,
                fill,
                stroke,
                ..
            } => {
                let corners = Corners {
                    star: true,
                    sides: *points,
                    inner_radius: fraction(inner_radius.0),
                    rounded: fraction(rounded.0),
                    random_amount: fraction(random_amount.0),
                    random_seed: random_seed.unwrap_or(1),
                };
                let geometry = shapes::polygon(corners, bounds).ok_or(out_of_range)?;
                self.shape(bounds, geometry, fill.as_ref(), stroke.as_ref(), alpha, at)?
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
            // Its crop in its pixels exactly, and its fit as written (story
            // E4-07).
            Element::Image {
                resource,
                fit,
                crop,
                raster_hint,
                ..
            } => {
                let hint = raster_hint.as_ref().map(scene_hint);
                self.media
                    .image(resource.as_str(), bounds, *fit, crop.as_ref(), hint, alpha)
                    .map_err(|code| self.error(code, at))?
            }
            // Its usvg tree as items, contained in the box and clipped to
            // where it lands (story E4-07).
            Element::Svg { resource, .. } => {
                let (items, clip) = self
                    .media
                    .svg(resource.as_str(), index, bounds, alpha)
                    .map_err(|code| self.error(code, at))?;
                group.clip = Some(clip);
                items
            }
            Element::Barcode {
                data,
                symbology,
                human_readable,
                color,
                ..
            } => {
                let placed = placed(origin, transform, bounds, millidegrees);
                let ink = self.code_ink(color.as_ref(), alpha, at)?;
                let symbology = match symbology {
                    ElementSymbology::Code128 => Symbology::Code128,
                    ElementSymbology::Ean13 => Symbology::Ean13,
                    ElementSymbology::UpcA => Symbology::UpcA,
                    ElementSymbology::Code39 => Symbology::Code39,
                };
                let group = code::barcode(
                    &placed,
                    self.dpi,
                    symbology,
                    data.as_str(),
                    *human_readable,
                    &ink,
                )
                .map_err(|refusal| self.refusal(refusal, at))?;
                vec![Item::Group(group)]
            }
            Element::QrCode {
                data,
                error_correction,
                fit_to_box,
                quiet_zone,
                color,
                ..
            } => {
                let placed = placed(origin, transform, bounds, millidegrees);
                let ink = self.code_ink(color.as_ref(), alpha, at)?;
                let error_correction = match error_correction {
                    ElementErrorCorrection::L => ErrorCorrection::L,
                    ElementErrorCorrection::M => ErrorCorrection::M,
                    ElementErrorCorrection::Q => ErrorCorrection::Q,
                    ElementErrorCorrection::H => ErrorCorrection::H,
                };
                // The schema's 0 to 16 modules.
                let quiet_zone = u8::try_from(*quiet_zone)
                    .ok()
                    .filter(|modules| *modules <= 16)
                    .ok_or(out_of_range)?;
                let group = code::qr(
                    &placed,
                    self.dpi,
                    data.as_str(),
                    error_correction,
                    quiet_zone,
                    *fit_to_box,
                    &ink,
                )
                .map_err(|refusal| self.refusal(refusal, at))?;
                vec![Item::Group(group)]
            }
            // Set along its path, neither turned by its own rotation nor
            // clipped to its box, as the canvas sets it (story E4-13). A
            // story with a run in the bitmap face is set straight in its
            // box instead, as v5 prints it (E1 decision T8).
            Element::Text {
                path: Some(along),
                story,
                ..
            } if !self.in_bitmap_face(story.as_str()) => {
                group.transform = None;
                self.text_on_path(index, element, along, origin, alpha)?
            }
            // A frame whose every run is in the bitmap face, in whole dots
            // (story E4-11).
            Element::Text {
                story,
                inset,
                overflow,
                vertical_align,
                ..
            } if self.bitmap_story(story.as_str()).is_some() => {
                let story = self
                    .bitmap_story(story.as_str())
                    .ok_or(self.error(SceneErrorCode::Reference, at))?;
                // The scene's dpi, or in a scene without one decision 20's:
                // the scene keeps no dpi of its own, so codes stay as story
                // E4-08 draws them, and each item carries this dpi's dot.
                let dpi = self.dpi.unwrap_or(self.bitmap_dpi);
                let colours = self.text_colours(story, at)?;
                let boxes = self.frame_boxes(origin, transform, inset.0, bounds, millidegrees);
                let frame = bitmap::TextFrame {
                    frame: &boxes.frame,
                    content: &boxes.content,
                    overflow: match overflow {
                        ElementOverflow::NoWrap => Overflow::NoWrap,
                        ElementOverflow::WordWrap => Overflow::WordWrap,
                        ElementOverflow::Clip => Overflow::Clip,
                        ElementOverflow::ShrinkToFit => Overflow::ShrinkToFit,
                        ElementOverflow::AutoHeight => Overflow::AutoHeight,
                    },
                    vertical: match vertical_align {
                        ElementVerticalAlign::Top => Align::Start,
                        ElementVerticalAlign::Middle => Align::Middle,
                        ElementVerticalAlign::Bottom => Align::End,
                    },
                };
                bitmap::text(story, &frame, &boxes.page, dpi, &colours, alpha)
                    .map_err(|code| self.error(code, at))?
            }
            Element::Text {
                overflow, inset, ..
            } => {
                // Every frame but an `auto-height` one is drawn clipped to
                // its box, as v5 clips text (`v5/render.rs`,
                // `draw_embedded_line`) and the canvas does (story E4-10's
                // `FrameLayout::clipped`, story E4-12).
                if *overflow != ElementOverflow::AutoHeight {
                    group.clip = Some(Clip::Rect(bounds));
                }
                let boxes = self.frame_boxes(origin, transform, inset.0, bounds, millidegrees);
                self.text_frame(index, element, &boxes, alpha)?
            }
            // Never reached: `items` skips groups, which draw nothing.
            Element::Group { .. } => Vec::new(),
        };
        Ok(group)
    }

    /// The story `id` when every run of it is in the bitmap face, which the
    /// scene draws in whole dots (story E4-11).
    fn bitmap_story(&self, id: &str) -> Option<&'d Story> {
        let story = self
            .document
            .stories
            .iter()
            .find(|candidate| candidate.id.as_str() == id)?;
        (crate::bitmap::frame::story_faces(story, &self.document.fonts) == Ok(StoryFaces::Bitmap))
            .then_some(story)
    }

    /// The colour of each of a story's runs, its own or the defaults', or of
    /// a story without runs its defaults': black when there is none, as v5
    /// draws it.
    fn text_colours(&self, story: &Story, at: Option<usize>) -> Result<Vec<Colour>, SceneError> {
        let colour = |colour: Option<&ColorRef>| match colour {
            Some(colour) => self.colour(colour, at),
            None => Ok(Colour {
                rgba: [0, 0, 0, 255],
                spot: None,
            }),
        };
        let defaults = story.defaults.color.as_ref();
        if story.runs.is_empty() {
            return Ok(vec![colour(defaults)?]);
        }
        story
            .runs
            .iter()
            .map(|run| colour(run.color.as_ref().or(defaults)))
            .collect()
    }

    /// The colour and alpha of a barcode's or a QR code's items: its colour,
    /// black when it has none, as v5 draws it.
    fn code_ink(
        &self,
        colour: Option<&ColorRef>,
        alpha: u16,
        at: Option<usize>,
    ) -> Result<Ink, SceneError> {
        Ok(Ink {
            colour: match colour {
                Some(colour) => self.colour(colour, at)?,
                None => Colour {
                    rgba: [0, 0, 0, 255],
                    spot: None,
                },
            },
            alpha,
        })
    }

    /// The error of a code that could not be drawn.
    fn refusal(&self, refusal: Refusal, at: Option<usize>) -> SceneError {
        match refusal {
            Refusal::OutOfRange => self.error(SceneErrorCode::OutOfRange, at),
            Refusal::Barcode => self.error(SceneErrorCode::Barcode, at),
            Refusal::Qr => self.error(SceneErrorCode::Qr, at),
            Refusal::QrTooSmall(dots) => SceneError {
                dots: Some(u32::try_from(dots).unwrap_or(u32::MAX)),
                ..self.error(SceneErrorCode::QrTooSmall, at)
            },
        }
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

    /// A text frame, in a build without `text-layout`, which cannot lay
    /// its story out: one of what the scene does not draw yet
    /// ([`SceneErrorCode::TextPending`]). With it, `text.rs` draws the frame
    /// (story E4-12).
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    fn text_frame(
        &mut self,
        index: usize,
        _element: &Element,
        _boxes: &FrameBoxes,
        _alpha: u16,
    ) -> Result<Vec<Item>, SceneError> {
        self.pending(index, SceneErrorCode::TextPending)
    }

    /// The boxes of a text frame at `origin` whose transform is
    /// `transform`, whose inset is `inset`, which the scene holds as
    /// `bounds` and which is turned by `millidegrees`, and the page it is
    /// drawn on.
    fn frame_boxes(
        &self,
        origin: [i64; 2],
        transform: &DocumentTransform,
        inset: i64,
        bounds: Rect,
        millidegrees: i64,
    ) -> FrameBoxes {
        let inset = inset.max(0);
        let inside = |length: u64| {
            length.saturating_sub(u64::try_from(inset).unwrap_or(0).saturating_mul(2))
        };
        let frame = placed(origin, transform, bounds, millidegrees);
        FrameBoxes {
            content: Placed {
                x: frame.x + i128::from(inset),
                y: frame.y + i128::from(inset),
                width: inside(frame.width),
                height: inside(frame.height),
                ..frame
            },
            frame,
            page: bitmap::Page {
                width: self.page.size.width.0.get(),
                height: self.page.size.height.0.get(),
                bleed: u64::try_from(self.page.bleed.0).unwrap_or(0),
            },
        }
    }

    /// A text frame set along a path, in a build without `text-layout`:
    /// [`SceneErrorCode::TextPending`], as any text frame. With it,
    /// `text.rs` sets the frame along its path (story E4-13).
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    fn text_on_path(
        &mut self,
        index: usize,
        _element: &Element,
        _along: &crate::model::generated::TextOnPath,
        _origin: [i64; 2],
        _alpha: u16,
    ) -> Result<Vec<Item>, SceneError> {
        self.pending(index, SceneErrorCode::TextPending)
    }

    /// Whether the story whose id is `story` has a run in the bitmap face:
    /// the font of one of its runs, or of its defaults when it has none, is
    /// the built-in face. Not for a story the document lacks, nor for a font
    /// it lacks, which the frame reports when it is laid out.
    fn in_bitmap_face(&self, story: &str) -> bool {
        let document = self.document;
        let Some(story) = document
            .stories
            .iter()
            .find(|candidate| candidate.id.as_str() == story)
        else {
            return false;
        };
        let builtin = |font: &str| {
            document
                .fonts
                .iter()
                .find(|candidate| candidate.id.as_str() == font)
                .is_some_and(|font| matches!(font.source, FontSource::Builtin(_)))
        };
        if story.runs.is_empty() {
            return builtin(story.defaults.font.as_str());
        }
        story
            .runs
            .iter()
            .any(|run| builtin(run.font.as_ref().unwrap_or(&story.defaults.font).as_str()))
    }

    /// A shape of every kind but a path, as one item, its paints laid out
    /// in its box as the canvas's CSS lays them out (story E4-06), or none
    /// when it draws nothing (see [`Self::painted`]).
    fn shape(
        &self,
        bounds: Rect,
        geometry: Geometry,
        fill: Option<&DocumentPaint>,
        stroke: Option<&DocumentStroke>,
        alpha: u16,
        at: Option<usize>,
    ) -> Result<Vec<Item>, SceneError> {
        let layout = Layout::Css(bounds);
        self.painted(bounds, geometry, layout, fill, stroke, alpha, at)
    }

    /// A shape, as one item, its paints laid out as `layout` says, or none
    /// when it draws nothing: an outline 0 wide draws nothing and is left
    /// out, and a shape with neither a fill nor an outline draws nothing
    /// (story E4-05, task 4, as E3-11 settled it). Its paints are resolved
    /// first, so a reference that names nothing is refused whether it draws
    /// or not.
    #[allow(clippy::too_many_arguments)]
    fn painted(
        &self,
        bounds: Rect,
        geometry: Geometry,
        layout: Layout,
        fill: Option<&DocumentPaint>,
        stroke: Option<&DocumentStroke>,
        alpha: u16,
        at: Option<usize>,
    ) -> Result<Vec<Item>, SceneError> {
        let fill = fill
            .map(|paint| self.paint(paint, layout, at))
            .transpose()?;
        let stroke = stroke
            .map(|stroke| self.stroke(stroke, layout, at))
            .transpose()?
            .filter(|stroke| stroke.width > 0.0);
        if fill.is_none() && stroke.is_none() {
            return Ok(Vec::new());
        }
        Ok(vec![Item::Shape(Shape {
            bounds,
            geometry,
            fill,
            stroke,
            alpha,
        })])
    }

    /// A path's shapes: one, or, for a 3D box whose faces have their own
    /// fills (`faceFills`), as the canvas draws it (`ElementLayer.svelte`):
    /// one shape per face that has a fill, with that fill and no outline,
    /// and then, when it has an outline, the whole path, every face, with
    /// the outline and no fill. The path's own fill is not drawn. Its paints
    /// are laid out in the unit square of the box its geometry spans, as the
    /// canvas's SVG lays them out (story E4-06, [`paint::path_box`]).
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
        let layout = Layout::UnitSquare(paint::path_box(&commands, bounds));
        let face_fills = match generator {
            Some(PathGenerator::Box3d { face_fills, .. }) if !face_fills.is_empty() => face_fills,
            _ => {
                let geometry = Geometry::Path {
                    commands,
                    fill_rule,
                };
                return self.painted(bounds, geometry, layout, fill, stroke, alpha, at);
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
        shapes.extend(self.painted(bounds, geometry, layout, None, stroke, alpha, at)?);
        Ok(shapes)
    }

    /// An outline, its paint laid out as the fill's is: in the box of the
    /// shape's fill, as SVG lays out an outline's gradient, and as the
    /// canvas would lay out a gradient outline, which it draws in the
    /// gradient's first colour (story E3-11's limit). Its dashes are the
    /// canvas's, in micrometres, whatever its width (story E4-06).
    fn stroke(
        &self,
        stroke: &DocumentStroke,
        layout: Layout,
        at: Option<usize>,
    ) -> Result<Stroke, SceneError> {
        Ok(Stroke {
            paint: self.paint(&stroke.paint, layout, at)?,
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
            dash_offset: 0.0,
            miter_limit: DEFAULT_MITER_LIMIT,
        })
    }

    /// A paint with its colours resolved, and a gradient or a pattern laid
    /// out on the page as `layout` says, as the canvas lays it out (story
    /// E4-06): a linear gradient as a [`Paint::Axial`], a radial one as a
    /// [`Paint::Elliptical`] about the box's centre, and a pattern as the
    /// [`Tile`](super::types::Tile) its scale gives.
    fn paint(
        &self,
        paint: &DocumentPaint,
        layout: Layout,
        at: Option<usize>,
    ) -> Result<Paint, SceneError> {
        let out_of_range = self.error(SceneErrorCode::OutOfRange, at);
        Ok(match paint {
            DocumentPaint::Solid { color } => Paint::Solid {
                colour: self.colour(color, at)?,
            },
            DocumentPaint::Linear { angle, stops } => {
                let (start, end) = paint::linear(angle.0, layout).ok_or(out_of_range)?;
                Paint::Axial {
                    start,
                    end,
                    stops: self.stops(stops, at)?,
                    spread: Spread::Pad,
                }
            }
            // A radial gradient has no angle: the schema keeps it for linear
            // ones only.
            DocumentPaint::Radial { stops, .. } => {
                let (centre, radius_x, radius_y) = paint::radial(layout).ok_or(out_of_range)?;
                Paint::Elliptical {
                    centre,
                    radius_x,
                    radius_y,
                    focus: centre,
                    stops: self.stops(stops, at)?,
                    spread: Spread::Pad,
                }
            }
            DocumentPaint::Pattern {
                background,
                foreground,
                pattern,
                scale,
            } => {
                let pattern = match pattern {
                    PaintPattern::Dots => Pattern::Dots,
                    PaintPattern::Diagonal => Pattern::Diagonal,
                    PaintPattern::Grid => Pattern::Grid,
                };
                Paint::Pattern {
                    pattern,
                    foreground: self.colour(foreground, at)?,
                    background: self.colour(background, at)?,
                    tile: paint::tile(pattern, scale.get(), layout.rect()).ok_or(out_of_range)?,
                }
            }
        })
    }

    /// A gradient's stops in the document's order, each offset at least the
    /// largest before it, as CSS (CSS Images 3, "color stop fixup") and SVG
    /// move a stop that lies before an earlier one onto it.
    fn stops(
        &self,
        stops: &[crate::model::generated::GradientStop],
        at: Option<usize>,
    ) -> Result<Vec<Stop>, SceneError> {
        let mut largest = 0;
        stops
            .iter()
            .map(|stop| {
                largest = largest.max(permille(stop.offset.0));
                Ok(Stop {
                    offset: largest,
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
pub(super) fn path_commands(
    commands: &[DocumentCommand],
    bounds: Rect,
) -> Option<Vec<PathCommand>> {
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

/// A text frame's boxes, in whole micrometres from the page's corner, and
/// the page it is drawn on: what its cells in the bitmap face are placed
/// on and clipped to, on dots (stories E4-11 and E4-51).
struct FrameBoxes {
    /// The frame's box, which clips its text in the bitmap face (decision
    /// 22 of the E4 stories).
    frame: Placed,
    /// Its content box, its box less its inset on each side, which its
    /// story is laid out in.
    content: Placed,
    page: bitmap::Page,
}

/// An element's box as the code module reads it: in whole micrometres from
/// the page's corner, and as the scene holds it.
fn placed(
    origin: [i64; 2],
    transform: &DocumentTransform,
    bounds: Rect,
    millidegrees: i64,
) -> Placed {
    Placed {
        x: i128::from(origin[0]) + i128::from(transform.x.0),
        y: i128::from(origin[1]) + i128::from(transform.y.0),
        width: transform.width.0.get(),
        height: transform.height.0.get(),
        bounds,
        turned: millidegrees != 0,
    }
}

/// A length or a coordinate as the scene holds it, rounded to whole
/// nanometres, so that the scene's JSON form reads back exactly (see the
/// module documentation, "Types"). `None` past [`MAX_COORDINATE`], and for a
/// value that is not a number.
pub(super) fn coordinate(micrometres: f64) -> Option<f64> {
    let rounded = (micrometres * 1000.0).round() / 1000.0;
    (rounded.abs() <= MAX_COORDINATE).then_some(rounded)
}

/// The point at `x`, `y` as the scene holds it (see [`coordinate`]).
pub(super) fn point(x: f64, y: f64) -> Option<Point> {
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

    use serde_json::{Value, json};

    use super::{Builder, Item, OPACITY_DEPTH, PathCommand, Point, inside, permille, subpaths};
    use crate::model::StudioDocument;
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

    /// A page of `groups` groups, each in the next, `g0` the innermost,
    /// with `leaves` rectangles in `g0`, and then `cycle` groups that hold
    /// each other in a cycle, which `validate` refuses (rule 3), each with
    /// a rectangle of its own. Every group is at 999.
    fn chained(groups: usize, leaves: usize, cycle: usize) -> StudioDocument {
        let rectangle = |id: String| {
            json!({
                "id": id,
                "type": "rectangle",
                "transform": {"x": 0, "y": 0, "width": 10, "height": 10},
                "fill": {"type": "solid", "color": "#000000"}
            })
        };
        let group = |id: String, children: Vec<String>| {
            json!({
                "id": id,
                "type": "group",
                "transform": {"x": 0, "y": 0, "width": 10, "height": 10},
                "opacity": 999,
                "children": children
            })
        };
        let mut elements: Vec<Value> = (0..leaves)
            .map(|leaf| rectangle(format!("leaf{leaf}")))
            .collect();
        for level in 0..groups {
            let children = match level {
                0 => (0..leaves).map(|leaf| format!("leaf{leaf}")).collect(),
                _ => vec![format!("g{}", level - 1)],
            };
            elements.push(group(format!("g{level}"), children));
        }
        for at in 0..cycle {
            elements.push(rectangle(format!("in-c{at}")));
            let next = format!("c{}", (at + 1) % cycle);
            elements.push(group(format!("c{at}"), vec![format!("in-c{at}"), next]));
        }
        serde_json::from_value(json!({
            "format": "makersbrain.studio",
            "version": 6,
            "id": "chained",
            "title": "Chained",
            "createdAt": "2026-12-28T10:00:00Z",
            "modifiedAt": "2026-12-28T10:00:00Z",
            "pages": [{"id": "p", "size": {"width": 1000, "height": 1000}, "elements": elements}],
            "stories": [],
            "fonts": [],
            "resources": [],
            "outputs": [{"id": "o", "name": "O", "kind": "pdf", "colour": {"space": "srgb"}}]
        }))
        .unwrap()
    }

    /// The links from an element to the one that encloses it that building
    /// the page of [`chained`] follows, and the alphas of its rectangles.
    fn build_chained(groups: usize, leaves: usize, cycle: usize) -> (usize, Vec<u16>) {
        let document = chained(groups, leaves, cycle);
        let options = super::SceneOptions::default();
        let mut builder = Builder::new(&document, &document.pages[0], 0, None, false, &options);
        let alphas = builder
            .items()
            .unwrap()
            .iter()
            .map(|item| match item {
                Item::Group(group) => match group.items.as_slice() {
                    [Item::Shape(shape)] => shape.alpha,
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            })
            .collect();
        (builder.links, alphas)
    }

    /// Each group's visibility, locking and zone are worked out once per
    /// page, and an element's opacity reads its 32 nearest groups at most,
    /// so the work grows with the page's elements however deep the groups
    /// nest: for 5,000 rectangles in the innermost of 4,999 groups, each
    /// group once and then 32 groups per rectangle, 164,999 links, where
    /// walking each rectangle's whole chain followed 4,999 links for each of
    /// the 5,000.
    #[test]
    fn a_deep_chain_of_groups_is_walked_once() {
        let (links, alphas) = build_chained(4_999, 5_000, 0);
        assert_eq!(links, 4_999 + 5_000 * OPACITY_DEPTH);
        assert_eq!(alphas, vec![968; 5_000]);
        // Shallower than 32 groups, a rectangle's opacity reads them all.
        let (links, alphas) = build_chained(10, 50, 0);
        assert_eq!(links, 10 + 50 * 10);
        assert_eq!(alphas, vec![990; 50]);
    }

    /// A cycle of 100 groups, each with a rectangle: each group of the cycle
    /// is reached once, however many of its rectangles need it, and each
    /// rectangle's opacity reads 32 of the groups.
    #[test]
    fn a_cycle_of_groups_is_walked_once() {
        let (links, alphas) = build_chained(0, 0, 100);
        assert_eq!(links, 100 + 100 * OPACITY_DEPTH);
        assert_eq!(alphas, vec![968; 100]);
        // Fewer than 32, each group once for each rectangle's opacity.
        let (links, alphas) = build_chained(0, 0, 3);
        assert_eq!(links, 3 + 3 * 3);
        assert_eq!(alphas, vec![997; 3]);
    }

    #[test]
    fn permille_values_stay_within_0_and_1000() {
        assert_eq!(permille(-5), 0);
        assert_eq!(permille(640), 640);
        assert_eq!(permille(i64::MAX), 1000);
    }
}
