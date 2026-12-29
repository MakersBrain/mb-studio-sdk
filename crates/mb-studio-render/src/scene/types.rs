// SPDX-License-Identifier: AGPL-3.0-or-later
//! The types of a page scene and their JSON form (see the module
//! documentation of [`scene`](super), "Types").

use std::fmt;

use serde::de::{self, Deserializer};
use serde::ser::{SerializeStruct, Serializer};
use serde::{Deserialize, Serialize};

/// A point, in micrometres. The coordinates the builder computes are whole
/// nanometres (see the module documentation, "Types").
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Micrometres to the right of the origin.
    pub x: f64,
    /// Micrometres below the origin.
    pub y: f64,
}

/// A width and a height, in micrometres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

/// An upright rectangle: its top-left corner and its size, in micrometres,
/// or, for an image's [`source`](Image::source), in the image's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

impl Rect {
    /// The rectangle's centre.
    #[must_use]
    pub fn centre(&self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }
}

/// One page, drawn: everything every backend draws of it, in paint order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageScene {
    /// The page's size: its trim box, at the origin.
    pub size: Size,
    /// The cut shape of the finished piece (decision W1). It clips nothing:
    /// the PDF backend writes it as the trim box, the canvas shows it.
    pub trim: Trim,
    /// How far the artwork runs past the trim on each side.
    pub bleed: f64,
    /// The resolution, in dots per inch, of the output the scene was built
    /// for: the profile's `dpi`, or the call's for a profile without one.
    /// The items that keep to whole dots (barcodes and QR codes, story E4-08;
    /// the bitmap face, story E4-11) were placed on this grid. `None` for a
    /// vector output that has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpi: Option<u16>,
    /// The page's background, under every item, drawn over the whole
    /// [`bleed_box`](Self::bleed_box), which is also the box the builder
    /// laid a gradient or a pattern background out in, as the canvas lays
    /// out a shape's (story E4-06). `None`: nothing is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Paint>,
    /// The items, bottom first. Each element the page draws is one
    /// [`Group`] here, whose [`element`](Group::element) names it.
    pub items: Vec<Item>,
    /// The raster images that the placed SVGs of the page embed, which no
    /// resource of the document holds: each once, under the SHA-256 of its
    /// bytes, which an [`Image`]'s [`resource`](Image::resource) names, in
    /// the order the scene first draws them (story E4-07).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedded: Vec<EmbeddedImage>,
    /// What the scene leaves out of the placed SVGs it draws, so that the
    /// caller can say so: once per element and part, in paint order (story
    /// E4-07).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<LeftOut>,
}

impl PageScene {
    /// The page grown by its bleed on every side: what a vector output's
    /// media box holds, and what every item is clipped to. The dots backend
    /// draws the page alone, as v5 does.
    #[must_use]
    pub fn bleed_box(&self) -> Rect {
        Rect {
            x: -self.bleed,
            y: -self.bleed,
            width: self.size.width + 2.0 * self.bleed,
            height: self.size.height + 2.0 * self.bleed,
        }
    }

    /// The scene's JSON form, indented by two spaces and ended with a line
    /// feed. The same scene always gives the same text.
    #[must_use]
    pub fn to_json(&self) -> String {
        // Serialising these types cannot fail: every map key is a string and
        // every value one serde_json writes.
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// A scene from its JSON form.
    ///
    /// # Errors
    ///
    /// serde_json's error when the text is not a scene's JSON form.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

/// The cut shape of the finished piece (decision W1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "camelCase")]
pub enum Trim {
    /// A rectangle, with rounded corners when the radius is above 0.
    #[serde(rename_all = "camelCase")]
    Rectangle {
        /// The corners' radius.
        corner_radius: f64,
    },
    /// The ellipse inscribed in the page: a round sticker.
    Round,
}

/// Something the scene draws.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Item {
    /// A filled or stroked shape.
    Shape(Shape),
    /// A raster image.
    Image(Image),
    /// Glyphs of an outline face (story E4-12).
    GlyphRun(GlyphRun),
    /// Cells of the built-in bitmap face (story E4-11).
    BitmapText(BitmapText),
    /// Items placed and clipped together.
    Group(Group),
}

/// Items placed and clipped together.
///
/// A group at the top of the scene, whose [`element`](Self::element) is set,
/// is one placement of one element, and the unit every backend composites:
/// its items are drawn as one, opaque, and the result is composited once
/// over what is below at the alpha they share, as v5 blends each element
/// back (`v5/render.rs`, `blend_back`) and the canvas draws each element at
/// its opacity. So the fill and the outline of a translucent shape, or two
/// glyphs that overlap, do not darken where they cross. A v6 group is never
/// composited: it is not in the scene, and its opacity multiplies into the
/// alpha of each element in it (decision 9). A group inside an element's
/// items (a placed SVG's, story E4-07) is drawn as part of its element; only
/// such a group may have an [`opacity`](Self::opacity), the SVG's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// The index, in the page's `elements`, of the element this group draws.
    /// Each element the page draws is one group at the top of the scene, two
    /// or more when a zone that clones the element's zone draws it again,
    /// each composited on its own as v5 blends each placement; the groups
    /// inside an element's items (a placed SVG's, a code's) have none. Every
    /// item of one element's group has the same alpha, the element's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<usize>,
    /// The element's locking with its groups applied: a locked group locks
    /// its children. No backend reads it; it is there for an editor that
    /// picks elements from the scene.
    #[serde(default, skip_serializing_if = "is_false")]
    pub locked: bool,
    /// How the items are placed in the group's parent: an element's
    /// rotation about the centre of its box, or the matrix that turns, skews
    /// or mirrors an image a placed SVG embeds. `None`: as they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    /// What the items are clipped to, in the items' coordinates; the
    /// [`transform`](Self::transform) turns the clip with them. `None`:
    /// nothing but the bleed box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Clip>,
    /// The barcode or QR code the items draw, for a group inside a barcode's
    /// or a QR code's element group (story E4-08): its kind and data, which
    /// the SVG backend writes as its `data-mb` markers (story E4-29), and
    /// which tell the dots backend to draw the items solid (see [`Code`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    /// The opacity, in permille, of a group of a placed SVG, as the SVG's
    /// `opacity` on a `<g>` or on an element gives it (story E4-07): the
    /// group's items are drawn as one, inside their element, and composited
    /// at this opacity, as SVG composites them and as the canvas and v5
    /// (through resvg) draw a placed SVG. `None`: opaque. A group at the top
    /// of the scene never has one: decision 9, which multiplies the
    /// opacities of the document's groups, is about those, not about an
    /// SVG's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<u16>,
    /// The items, bottom first.
    pub items: Vec<Item>,
}

/// A barcode or a QR code, as its group carries it (story E4-08): what the
/// element says, with its template expressions filled, as the document the
/// scene was built from holds it.
///
/// Its group holds a [`Shape`] whose geometry is the code's
/// [`Modules`](Geometry::Modules) and whose fill is the code's colour, and,
/// for a barcode with its human-readable line, a [`BitmapText`] of that
/// line in the built-in bitmap face, as v5 draws it. A fitted QR code in a
/// scene with a [`dpi`](PageScene::dpi) may have a white square under its
/// modules, and may have no modules (see "Codes" in the module
/// documentation).
///
/// The dots backend draws every item of a code's group solid, never
/// dithered, as v5 draws codes (`v5/render.rs`, `Ink::machine_readable`)
/// and the editor's fitted code (`engine/thermal-qr.ts`, `solidInk`): a
/// colour whose grey, v5's Rec. 709 luma `(2126 r + 7152 g + 722 b) /
/// 10,000` rounded down, is below 128 prints black, and any other white.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Code {
    /// A barcode.
    #[serde(rename_all = "camelCase")]
    Barcode {
        /// Its type.
        symbology: Symbology,
        /// Its data, which its bars encode.
        data: String,
        /// Whether its data is written under its bars.
        #[serde(default, skip_serializing_if = "is_false")]
        human_readable: bool,
    },
    /// A QR code.
    #[serde(rename = "qr", rename_all = "camelCase")]
    Qr {
        /// Its data, which its modules encode.
        data: String,
        /// Its error correction level.
        error_correction: ErrorCorrection,
        /// The light modules around it, as the element writes them, from 0
        /// to 16.
        quiet_zone: u8,
        /// Whether its modules fill the shorter side of its box, each edge
        /// on the dot nearest its share of it at the scene's
        /// [`dpi`](PageScene::dpi), rather than being whole dots each (see
        /// "Codes" in the module documentation).
        #[serde(default, skip_serializing_if = "is_false")]
        fit_to_box: bool,
    },
}

/// A barcode's type, named as the document names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Symbology {
    /// Code 128.
    #[serde(rename = "code128")]
    Code128,
    /// EAN-13.
    #[serde(rename = "ean13")]
    Ean13,
    /// UPC-A.
    #[serde(rename = "upc-a")]
    UpcA,
    /// Code 39.
    #[serde(rename = "code39")]
    Code39,
}

/// A QR code's error correction level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCorrection {
    /// About 7 % of the codewords can be restored.
    L,
    /// About 15 %.
    M,
    /// About 25 %.
    Q,
    /// About 30 %.
    H,
}

// serde's `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
    !*value
}

/// How a group's items are placed in its parent.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Transform {
    /// Turned about `centre`, clockwise on the page (y grows downwards):
    /// an element's rotation. It stays in millidegrees, from 0 to 359,999,
    /// so that the dots backend turns it with v5's integer rotation
    /// (story E4-17).
    Rotate {
        /// The angle.
        millidegrees: i64,
        /// The point it turns about.
        centre: Point,
    },
    /// The affine map `x' = a x + c y + e`, `y' = b x + d y + f`: a raster
    /// image inside a placed SVG that the SVG turns, skews or mirrors (story
    /// E4-07). Every other transform of a placed SVG is applied to its
    /// coordinates. The image's own lengths are micrometres along its own
    /// axes, so `a`, `b`, `c` and `d` are ratios, each column of length 1,
    /// rounded to 10^-9, and `e` and `f` whole nanometres, so that the JSON
    /// form reads back exactly.
    Matrix {
        /// x' per x.
        a: f64,
        /// y' per x.
        b: f64,
        /// x' per y.
        c: f64,
        /// y' per y.
        d: f64,
        /// x' offset.
        e: f64,
        /// y' offset.
        f: f64,
    },
}

/// What a group's items are clipped to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Clip {
    /// An upright rectangle: a text frame's box, for every overflow but
    /// `auto-height` (story E4-12).
    Rect(Rect),
    /// The inside of a path: a shape of a placed SVG's clip path (story
    /// E4-07).
    #[serde(rename_all = "camelCase")]
    Path {
        /// The path.
        commands: Vec<PathCommand>,
        /// Which points are inside it, the shape's `clip-rule`.
        fill_rule: FillRule,
    },
    /// What any of the clips keeps: a placed SVG's clip path of more than
    /// one shape, or of none, which keeps nothing.
    Union {
        /// The clips.
        clips: Vec<Clip>,
    },
    /// What every one of the clips keeps: a placed SVG's clip path that is
    /// itself clipped, or a shape of one that is.
    Intersection {
        /// The clips.
        clips: Vec<Clip>,
    },
}

/// A filled or stroked shape: it has a fill, an outline, or both.
/// [`Shape::outline`] gives the path every backend fills and strokes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shape {
    /// The element's box: where a rectangle, an ellipse or a triangle is
    /// drawn, and the box the dots backend places a v5 kind by (story
    /// E4-17). Every kind but a path has its gradients and patterns laid out
    /// in it (story E4-06); a path has them laid out in the box its geometry
    /// spans.
    pub bounds: Rect,
    /// The shape's kind and outline.
    pub geometry: Geometry,
    /// The fill. `None`: not filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Paint>,
    /// The outline. `None`: none. The builder leaves out an outline 0
    /// wide, which draws nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
    /// The alpha, in permille, of the element the shape belongs to: its
    /// opacity times its v6 groups'. The shape is drawn opaque with the rest
    /// of its element's group, the outline over the fill, and the group is
    /// composited once at this alpha (see [`Group`]); it is not applied to
    /// the fill and the outline one by one.
    pub alpha: u16,
}

/// A shape's kind, kept so that the dots backend draws the kinds v5 draws
/// with v5's integer rules (story E4-17), with the geometry the canvas draws
/// (story E4-05). [`Shape::outline`] turns it into the path the raster, PDF
/// and SVG backends draw.
///
/// Where the outline runs depends on the kind, as the canvas draws it (story
/// E4-05, task 2; `element-style.ts`): a rectangle's and an ellipse's lies
/// inside [`Shape::bounds`], inset by half its width, so the shape keeps to
/// its box; every other kind's is centred on its edges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Geometry {
    /// A rectangle filling [`Shape::bounds`].
    Rect {
        /// Its corner radius: the document's, at most half the shorter side
        /// of [`Shape::bounds`], as the canvas draws it. An outline runs
        /// inside the box with corners of this radius, which
        /// [`Shape::outline`] cuts to half the inset box's width across and
        /// half its height down, as SVG draws a `rect`.
        radius: f64,
    },
    /// The ellipse inscribed in [`Shape::bounds`].
    Ellipse,
    /// The triangle in [`Shape::bounds`], its apex at the top centre and its
    /// base along the bottom.
    Triangle,
    /// A straight segment: a line through the middle of its box.
    Line {
        /// Where it starts.
        from: Point,
        /// Where it ends.
        to: Point,
    },
    /// A closed polygon through its corners: a polygon's or a star's without
    /// rounded corners, whose rounded ones are a [`Geometry::Path`].
    Polygon {
        /// The corners, in order.
        points: Vec<Point>,
    },
    /// A path.
    #[serde(rename_all = "camelCase")]
    Path {
        /// Its commands, in micrometres.
        commands: Vec<PathCommand>,
        /// Which points are inside it.
        fill_rule: FillRule,
    },
    /// The modules of a barcode or a QR code (story E4-08): a grid of
    /// upright cells, each dark or light, where each dark cell is filled.
    /// Never stroked. In a scene with a [`dpi`](PageScene::dpi) every edge
    /// lies on a whole dot, so the dots backend fills each dark cell's dots
    /// exactly, the dots from its left edge's to its right edge's, as v5
    /// fills a module (`v5/render.rs`, `rect`).
    Modules {
        /// The x of each column's left edge, left to right, and then the
        /// last column's right edge: one more than the columns.
        columns: Vec<f64>,
        /// The y of each row's top edge, top to bottom, and then the last
        /// row's bottom edge: one more than the rows.
        rows: Vec<f64>,
        /// Each row, top first, as text: a character for each column, `1`
        /// for a dark cell and `0` for a light one.
        dark: Vec<String>,
    },
}

/// One command of a path, in micrometres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PathCommand {
    /// Starts a subpath at the point.
    #[serde(rename = "M")]
    MoveTo(Point),
    /// A straight segment to the point.
    #[serde(rename = "L")]
    LineTo(Point),
    /// A quadratic curve through a control point to the point.
    #[serde(rename = "Q")]
    QuadTo(Point, Point),
    /// A cubic curve through two control points to the point.
    #[serde(rename = "C")]
    CubicTo(Point, Point, Point),
    /// Closes the subpath.
    #[serde(rename = "Z")]
    Close,
}

/// Which points are inside a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FillRule {
    /// A point the path winds round a number of times other than 0.
    Nonzero,
    /// A point the path crosses an odd number of times to reach.
    Evenodd,
}

/// An outline. Where it runs, inside the box or centred on the edges, is
/// the shape's kind's (see [`Geometry`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stroke {
    /// Its paint.
    pub paint: Paint,
    /// Its width: inside the box for a rectangle or an ellipse, half each
    /// side of the edges for the other kinds.
    pub width: f64,
    /// Its dashes, in micrometres: on, off, on and so on, from the start of
    /// each subpath, whatever the width, as the canvas draws them
    /// (`element-style.ts`, `strokeDashArray`): 3,000 on and 2,000 off for
    /// `dashed`, 600 and 1,400 for `dotted`. Empty: solid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dash: Vec<f64>,
    /// How far into its dashes each subpath starts, in micrometres: a placed
    /// SVG's `stroke-dashoffset` (story E4-07). 0 for every other outline.
    #[serde(default, skip_serializing_if = "is_zero_length")]
    pub dash_offset: f64,
    /// Its ends.
    pub cap: Cap,
    /// Its corners.
    pub join: Join,
    /// How long a mitred corner may be, as a ratio of the width, past which
    /// it is bevelled: [`DEFAULT_MITER_LIMIT`], 4, but where a placed SVG
    /// sets its own `stroke-miterlimit` (story E4-07), in thousandths.
    #[serde(
        default = "default_miter_limit",
        skip_serializing_if = "is_default_miter_limit"
    )]
    pub miter_limit: f64,
}

/// The miter limit of an outline that sets none: 4, SVG's default
/// `stroke-miterlimit`, with which resvg draws the projection's drawings
/// for v5 today. A PDF's and a 2D canvas's own default is 10, so a backend
/// that draws through either sets it.
pub const DEFAULT_MITER_LIMIT: f64 = 4.0;

fn default_miter_limit() -> f64 {
    DEFAULT_MITER_LIMIT
}

// serde's `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref, clippy::float_cmp)]
fn is_default_miter_limit(value: &f64) -> bool {
    *value == DEFAULT_MITER_LIMIT
}

// serde's `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_length(value: &f64) -> bool {
    *value == 0.0
}

/// The ends of an outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cap {
    /// Cut square at the end.
    Butt,
    /// Rounded past the end by half the width.
    Round,
    /// Squared past the end by half the width.
    Square,
}

/// The corners of an outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Join {
    /// Pointed.
    Miter,
    /// Rounded.
    Round,
    /// Cut off.
    Bevel,
}

/// What an area is painted with: the schema's paints, with colours
/// resolved, and each gradient and pattern laid out on the page, in the
/// coordinates of the item it paints, as the canvas lays it out (story
/// E4-06): the builder laid it out in the box of that item ([`Shape::bounds`],
/// the box a path's geometry spans, or the page's bleed box for the
/// background), so no backend needs the box.
///
/// Between two stops, a gradient's colours are mixed with straight alpha, as
/// SVG and PDF mix them, each channel along the gradient on its own. The
/// canvas's CSS gradients mix premultiplied colours, which only differs
/// between two stops whose alphas and colours both differ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
#[non_exhaustive]
pub enum Paint {
    /// One colour.
    Solid {
        /// The colour.
        colour: Colour,
    },
    /// A linear gradient between two points of the page: the document's
    /// `linear` paint as the canvas lays it out (story E4-06), or a placed
    /// SVG's `linearGradient` with every transform applied (story E4-07).
    /// Offset 0 lies on the line through `start` square to the axis, 1000 on
    /// the line through `end`. Where the two coincide, the area takes the
    /// last stop's colour, as SVG paints it.
    ///
    /// The document's angle, in millidegrees, is read as the canvas reads it:
    /// for every shape but a path and for the background, as a CSS
    /// `linear-gradient` of its box, pointing up at 0 and turning clockwise,
    /// from the perpendicular through one corner of the box to the one
    /// through the opposite corner (`element-style.ts`, `fillPaint`); for a
    /// path, as an SVG `linearGradient` of `objectBoundingBox` units, from
    /// the left edge to the right one of the unit square of the box its
    /// geometry spans, turned clockwise about the square's centre and then
    /// stretched with the square to the box (`ElementLayer.svelte`):
    /// `start` and `end` are where that stretched gradient's offsets 0 and
    /// 1000 lie on the page, where its offsets change square to the line
    /// between them. Either way it carries on past its ends with its end
    /// colours ([`Spread::Pad`]).
    Axial {
        /// Where offset 0 lies.
        start: Point,
        /// Where offset 1000 lies.
        end: Point,
        /// Its stops, in the document's or the SVG's order.
        stops: Vec<Stop>,
        /// How it carries on past its ends.
        spread: Spread,
    },
    /// A radial gradient on the page: the document's `radial` paint as the
    /// canvas lays it out (story E4-06), or a placed SVG's `radialGradient`
    /// with every transform applied (story E4-07). Offset 1000 lies on the
    /// ellipse `centre + radius_x cos t + radius_y sin t`, a circle when the
    /// two radii are square to each other and as long, and offset 0 at
    /// `focus`, as SVG's `fx` and `fy` give it: the gradient is the circle
    /// of radius 1 about the origin, with its focal point, mapped to the page
    /// by `x' = radius_x.x x + radius_y.x y + centre.x` and
    /// `y' = radius_x.y x + radius_y.y y + centre.y`.
    ///
    /// The document's radial gradient runs from the centre of its box, which
    /// is its focus: for every shape but a path and for the background, to
    /// the box's farthest corner, a circle, as CSS's
    /// `radial-gradient(circle)` that the canvas paints; for a path, to the
    /// ellipse inscribed in the box its geometry spans, SVG's default
    /// `radialGradient`, as the projection's drawings print it (the canvas
    /// draws a path's radial gradient as a linear one). It carries on past
    /// its outer circle with its last colour ([`Spread::Pad`]).
    #[serde(rename_all = "camelCase")]
    Elliptical {
        /// The centre of the outer circle.
        centre: Point,
        /// Where the gradient's radius along its own x runs from `centre`.
        radius_x: Point,
        /// Where its radius along its own y runs from `centre`.
        radius_y: Point,
        /// Where offset 0 lies.
        focus: Point,
        /// Its stops, in the document's or the SVG's order.
        stops: Vec<Stop>,
        /// How it carries on past its outer circle.
        spread: Spread,
    },
    /// The document's `pattern` paint: a tile repeated across and down, as
    /// the canvas lays it out in the box (story E4-06).
    Pattern {
        /// The tile's kind, as the document names it.
        pattern: Pattern,
        /// The colour of the tile's marks.
        foreground: Colour,
        /// The colour under them.
        background: Colour,
        /// The tile, laid out on the page.
        tile: Tile,
    },
}

/// One tile of a [`Paint::Pattern`], laid out on the page: the area the paint
/// covers is tiled with it, across and down, every [`size`](Self::size)
/// from [`origin`](Self::origin) in every direction. The background colour
/// fills the whole area, and the foreground fills the [`marks`](Self::marks)
/// of every tile over it, each tile clipped to itself, as an SVG `pattern`
/// or a PDF tiling pattern clips its cell.
///
/// The marks are one tile of the canvas's CSS background (story E4-06).
/// With `s` the document's `scale` in micrometres, from 500 to 20,000 as the
/// canvas clamps it, and the box the paint was laid out in:
///
/// - **dots**: a tile `s` wide from the top-left corner of the box, with a
///   dot at its centre, at least a CSS pixel (1/96 inch) and otherwise
///   0.125 `s` in radius, which runs past a tile smaller than 0.53 mm and
///   is clipped to it, as on the canvas;
/// - **diagonal**: a tile 0.6 √2 `s` wide from the bottom-left corner of the
///   box, with stripes from top left to bottom right, 0.2 `s` wide every 0.6
///   `s` across: one along the tile's diagonal, below it, and one across its
///   top-right corner;
/// - **grid**: a tile `s` wide from the bottom-left corner of the box, with
///   lines 0.1 `s` wide along its top and down its right side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tile {
    /// Where the top-left corner of one tile lies.
    pub origin: Point,
    /// The side of the square tile.
    pub size: f64,
    /// What the foreground fills in one tile, nonzero, as closed subpaths in
    /// micrometres from the tile's top-left corner. They do not overlap, and
    /// they may run past the tile, which clips them.
    pub marks: Vec<PathCommand>,
}

/// How a gradient carries on past its ends: SVG's `spreadMethod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Spread {
    /// Its end colours carry on.
    Pad,
    /// It runs back and forth.
    Reflect,
    /// It starts again.
    Repeat,
}

/// A gradient stop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// Where it lies along the gradient, in permille: never less than the
    /// offset of a stop before it, as CSS and SVG move a stop that lies
    /// before an earlier one onto it. Two stops at one offset make a hard
    /// edge, the earlier colour before it and the later one after.
    pub offset: u16,
    /// Its colour; transparency comes from the colour's alpha.
    pub colour: Colour,
}

/// The tile of a pattern paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pattern {
    /// A dot in each tile.
    Dots,
    /// Diagonal lines.
    Diagonal,
    /// A square grid.
    Grid,
}

/// An sRGB colour with straight alpha, and the spot channel it prints on,
/// if any.
///
/// Its JSON form is its hex text in lower case, `#rrggbb` when opaque and
/// `#rrggbbaa` otherwise, or for a spot colour an object with that text as
/// `rgba` and the [`Spot`] as `spot`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colour {
    /// Red, green, blue and alpha, from 0 to 255. For a spot colour, the
    /// swatch's `color`: its fallback, drawn wherever the spot is not kept.
    pub rgba: [u8; 4],
    /// The spot channel of a swatch with a `spot`, which the scene keeps so
    /// that a backend can keep, replace or leave out the channel as the
    /// profile's `colour.spots` says (stories E4-18 and E4-26). Boxed, so
    /// that the colours that have none, nearly all, stay small.
    pub spot: Option<Box<Spot>>,
}

impl Colour {
    /// The colour's hex text, `#rrggbb` or `#rrggbbaa`.
    #[must_use]
    pub fn hex(&self) -> String {
        let [r, g, b, a] = self.rgba;
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }

    /// The colour of hex text `#rrggbb` or `#rrggbbaa`, in either case,
    /// without a spot. `None` for any other text.
    #[must_use]
    pub fn from_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
        let alpha = if digits.len() == 8 { byte(6)? } else { 255 };
        Some(Self {
            rgba: [byte(0)?, byte(2)?, byte(4)?, alpha],
            spot: None,
        })
    }
}

impl Serialize for Colour {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.spot {
            None => serializer.serialize_str(&self.hex()),
            Some(spot) => {
                let mut object = serializer.serialize_struct("Colour", 2)?;
                object.serialize_field("rgba", &self.hex())?;
                object.serialize_field("spot", spot)?;
                object.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Colour {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Form {
            Hex(String),
            Spot { rgba: String, spot: Spot },
        }
        let invalid = |text: &str| de::Error::invalid_value(de::Unexpected::Str(text), &HexText);
        match Form::deserialize(deserializer)? {
            Form::Hex(text) => Self::from_hex(&text).ok_or_else(|| invalid(&text)),
            Form::Spot { rgba, spot } => {
                let colour = Self::from_hex(&rgba).ok_or_else(|| invalid(&rgba))?;
                Ok(Self {
                    spot: Some(Box::new(spot)),
                    ..colour
                })
            }
        }
    }
}

/// What [`Colour`]'s deserialiser expects.
struct HexText;

impl de::Expected for HexText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a colour as #rrggbb or #rrggbbaa")
    }
}

/// The spot channel a colour prints on: its swatch's `spot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    /// The swatch's id.
    pub swatch: String,
    /// The channel's name, which a PDF writes as its separation.
    pub name: String,
    /// What the channel is for.
    pub role: SpotRole,
}

/// What a spot channel is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpotRole {
    /// An ink.
    Ink,
    /// A cut line.
    Cut,
    /// White ink.
    White,
    /// Varnish.
    Varnish,
    /// Foil.
    Foil,
    /// A score line.
    Score,
    /// A perforation.
    Perforation,
    /// An engraving.
    Engrave,
}

/// A raster image placed in a box: its [`source`](Self::source), a part of
/// it in its own pixels, drawn over [`target`](Self::target) and clipped to
/// [`bounds`](Self::bounds) (story E4-07). Each backend decodes it once per
/// resource hash ([`ImageCache`](super::ImageCache)).
///
/// The crop is exact: each edge of the document's crop, in permille, lies at
/// its permille of the image, a whole number of thousandths of a pixel,
/// where the projection rounds it to whole pixels (`project.rs`,
/// `crop_axis`). The fit is as the document writes it: `cover` covers the
/// box, which the projection draws as a stretch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    /// The element's box, which the image is clipped to: only a `cover`
    /// image's target runs past it. For an image inside a placed SVG, its
    /// target.
    pub bounds: Rect,
    /// The SHA-256 of the image's bytes: a resource of the document, whose
    /// bytes are in its `dataBase64` or in the resource store, or one of the
    /// scene's [`embedded`](PageScene::embedded) images.
    pub resource: String,
    /// The image's width and height in pixels, as its header gives them.
    pub pixels: PixelSize,
    /// The part of the image drawn, in its pixels from its top-left corner:
    /// the document's crop, each edge at its permille of the image, inside
    /// the image, in whole thousandths of a pixel, or the whole image. Never
    /// empty: a crop that shows nothing of the image draws no item.
    pub source: Rect,
    /// Where [`source`](Self::source) is drawn, in micrometres, as
    /// [`fit`](Self::fit) places it: the box for `stretch`; the largest
    /// rectangle of the source's proportions that fits the box, centred in
    /// it, for `contain`; the smallest that covers the box, centred on it,
    /// for `cover`.
    pub target: Rect,
    /// How the image, or its crop, fills the box.
    pub fit: Fit,
    /// How a monochrome output turns this image into dots, where it differs
    /// from the profile's `raster` (story E4-17).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<RasterHint>,
    /// Its element's alpha, in permille, at which its element's group is
    /// composited (see [`Group`]).
    pub alpha: u16,
}

/// The width and height of an image in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelSize {
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// A raster image that a placed SVG embeds as a data URL (story E4-07):
/// its bytes, which no resource of the document holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddedImage {
    /// The SHA-256 of the bytes, which an [`Image`]'s
    /// [`resource`](Image::resource) names.
    pub sha256: String,
    /// `image/png` or `image/jpeg`.
    pub media_type: String,
    /// The bytes, in base64.
    pub data_base64: String,
}

/// Something the scene leaves out of a placed SVG (story E4-07).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LeftOut {
    /// The index, in the page's `elements`, of the placed SVG.
    pub element: usize,
    /// What is left out of it.
    pub part: SvgPart,
}

/// A part of a placed SVG that the scene leaves out (story E4-07): what it
/// cannot draw as vectors in every backend. The scene draws the rest of the
/// SVG, the content of a group whose filter, mask or blend mode it leaves
/// out included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum SvgPart {
    /// Text: the module draws placed SVGs with usvg built without text, as
    /// v5 does with resvg.
    Text,
    /// A filter, such as a blur or a drop shadow: the group is drawn without
    /// it.
    Filter,
    /// A mask: the group is drawn without it.
    Mask,
    /// A blend mode other than normal: the group is drawn as normal.
    BlendMode,
    /// A pattern fill or outline, which is not drawn.
    Pattern,
    /// An embedded GIF or WebP image, which the scene does not decode yet
    /// (story E5-11 adds them).
    Image,
}

/// How an image fills its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// As large as fits, keeping its aspect, centred.
    Contain,
    /// As small as covers the box, keeping its aspect, centred and clipped
    /// to the box.
    Cover,
    /// Stretched to the box.
    Stretch,
}

/// An image's own raster settings, which take precedence over the profile's
/// `raster` for that image on a monochrome output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RasterHint {
    /// The dithering. `None`: the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dither: Option<Dither>,
    /// The threshold, from 0 to 255. `None`: the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<u8>,
    /// Whether the image's greys are inverted.
    #[serde(default, skip_serializing_if = "is_false")]
    pub invert: bool,
}

/// How a monochrome output turns grey into dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Dither {
    /// The printer side's choice.
    Auto,
    /// One threshold.
    Threshold,
    /// Ordered dithering.
    Bayer,
    /// Floyd-Steinberg error diffusion.
    FloydSteinberg,
    /// Atkinson error diffusion.
    Atkinson,
}

/// Glyphs of one outline face, size and colour, placed by the layout: one
/// glyph run of a line of a text frame (story E4-12; see "Text" in the
/// module documentation). A backend fills [`GlyphOutlines::run`](super::GlyphOutlines::run),
/// its glyphs' outlines in its face, slanted, in its colour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlyphRun {
    /// The SHA-256 of the font's resource.
    pub font: String,
    /// The font size, the em, in micrometres.
    pub size: f64,
    /// The colour, its swatch resolved.
    pub colour: Colour,
    /// The slant of a face set italic that has no italic style, in permille
    /// of the height (v5 slants by 213).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slant: u16,
    /// The glyphs, in order.
    pub glyphs: Vec<Glyph>,
    /// The text the glyphs' clusters index.
    pub text: String,
    /// Its element's alpha, in permille, at which its element's group is
    /// composited (see [`Group`]).
    pub alpha: u16,
}

// serde's `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(value: &u16) -> bool {
    *value == 0
}

/// One glyph of a [`GlyphRun`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Glyph {
    /// The glyph's id in the font.
    pub id: u32,
    /// The x of its origin on the baseline.
    pub x: f64,
    /// The y of its baseline.
    pub y: f64,
    /// The byte offset in [`GlyphRun::text`] of the first character of the
    /// glyph's cluster. Clusters rise from glyph to glyph in a left-to-right
    /// run and fall in a right-to-left one: for `ToUnicode`, a glyph's text
    /// runs from its cluster to the next greater cluster of the run, else to
    /// the end of the run's text.
    pub cluster: u32,
    /// How far the glyph turns about its origin, in millidegrees clockwise
    /// on the page, from 0 to 359,999: the tangent of the path a frame's
    /// text is set along (story E4-13), else 0, which the JSON form leaves
    /// out. Its baseline runs along the direction it turns to, and its
    /// slant leans along that baseline.
    #[serde(default, skip_serializing_if = "is_zero_rotation")]
    pub rotation: i64,
}

// serde's `skip_serializing_if` passes a reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_rotation(value: &i64) -> bool {
    *value == 0
}

/// Characters of the built-in 8x8 bitmap face, laid out in whole dots as v5
/// lays them out. Story E4-11 fills it for text frames, and story E4-51 for
/// the runs in the face of a frame that mixes it with an outline face (see
/// "Text in the bitmap face" in the module documentation); story E4-08
/// fills it for a barcode's human-readable line. Every backend draws the dots that
/// [`rectangles`](BitmapText::rectangles) gives: the dots backend sets them,
/// and the PDF and SVG backends fill each as a rectangle [`dot`](Self::dot)
/// micrometres to a dot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BitmapText {
    /// The side of one dot in micrometres, at the dpi its text is laid out
    /// at: the scene's; in a scene without one, decision 20's for a text
    /// frame, and its own for a barcode's human-readable line.
    pub dot: f64,
    /// The dots each of a cell's 8 by 8 bits covers, across and down.
    pub scale: u32,
    /// The colour, its swatch resolved.
    pub colour: Colour,
    /// How far an italic run's glyphs lean, as v5 slants them: each row of
    /// dots moves right by its height above the bottom of its cell, its
    /// baseline, times `slant / 1000`, rounded towards zero (v5 slants by
    /// 213). 0, upright, is left out of the JSON form.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub slant: u16,
    /// The characters that light a dot, each in its cell; of a text frame,
    /// those that can show on the page, off which v5 draws nothing.
    pub cells: Vec<BitmapCell>,
    /// The underlines, in the colour: each a rectangle of whole dots. None
    /// is left out of the JSON form.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<DotRect>,
    /// The box the cells and the underlines are clipped to, in dots: a text
    /// frame's box, its inset included (decision 22 of the E4 stories),
    /// placed on dots as v5 places a box, as v5 clips every text to its
    /// box. `None`, left out of the JSON form, for a barcode's
    /// human-readable line, whose cells keep only the bits inside its box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<DotClip>,
    /// Its element's alpha, in permille, at which its element's group is
    /// composited (see [`Group`]).
    pub alpha: u16,
}

impl BitmapText {
    /// The dots the text lights, as rectangles of whole dots from the
    /// page's corner, clipped to its [`clip`](Self::clip): v5's dots
    /// (`v5/render.rs`, `text`; `v5/render/runs.rs`, `draw_bitmap`). Each
    /// cell's bits of one row that touch become one rectangle `scale` dots
    /// high, or with a [`slant`](Self::slant), one per row of dots, each
    /// moved by its own shift; then each underline. Rectangles may overlap,
    /// in one colour. A cell that lies outside the clip is passed over, and
    /// of a slanted cell only the rows of dots inside the clip are visited,
    /// so the work grows with the cells the clip meets and, slanted, with
    /// their rows inside it. The scene keeps a text frame's cells on the
    /// page, each no larger than the page ([`SceneErrorCode::Limit`]).
    ///
    /// [`SceneErrorCode::Limit`]: super::SceneErrorCode::Limit
    #[must_use]
    pub fn rectangles(&self) -> Vec<DotRect> {
        let scale = i64::from(self.scale.max(1));
        let slant = i64::from(self.slant);
        let side = scale.saturating_mul(8);
        // A cell lights dots up to `side` dots right of it, and a slanted
        // one further by its top row's shift.
        let reach = side.saturating_add(side.saturating_mul(slant) / 1000);
        let mut rectangles = Vec::new();
        let mut push = |rectangle: DotRect| {
            if let Some(rectangle) = self.clipped(rectangle) {
                rectangles.push(rectangle);
            }
        };
        for cell in &self.cells {
            let baseline = cell.y.saturating_add(side);
            if !self.meets(cell.x, cell.x.saturating_add(reach), cell.y, baseline) {
                continue;
            }
            for (row, bits) in (0_i64..).zip(cell.rows) {
                let top = cell.y.saturating_add(row.saturating_mul(scale));
                let mut column: i64 = 0;
                while column < 8 {
                    if bits & (1 << column) == 0 {
                        column += 1;
                        continue;
                    }
                    let first = column;
                    while column < 8 && bits & (1 << column) != 0 {
                        column += 1;
                    }
                    let x = cell.x.saturating_add(first.saturating_mul(scale));
                    let width = (column - first).saturating_mul(scale);
                    if slant == 0 {
                        push(DotRect {
                            x,
                            y: top,
                            width,
                            height: scale,
                        });
                        continue;
                    }
                    let (start, end) = self.rows(top, top.saturating_add(scale));
                    for y in start..end {
                        let shift = baseline.saturating_sub(y).saturating_mul(slant) / 1000;
                        push(DotRect {
                            x: x.saturating_add(shift),
                            y,
                            width,
                            height: 1,
                        });
                    }
                }
            }
        }
        for rule in &self.rules {
            push(*rule);
        }
        rectangles
    }

    /// Whether the clip meets the dots from `left` to `right` and from `top`
    /// to `bottom`, the latter excluded.
    fn meets(&self, left: i64, right: i64, top: i64, bottom: i64) -> bool {
        let (top, bottom) = self.rows(top, bottom);
        top < bottom
            && self
                .clip
                .is_none_or(|clip| left < clip.x.saturating_add(clip.width) && right > clip.x)
    }

    /// The rows of dots from `top` to `bottom`, the latter excluded, that
    /// lie in the clip.
    fn rows(&self, top: i64, bottom: i64) -> (i64, i64) {
        match self.clip {
            None => (top, bottom),
            Some(clip) => (
                top.max(clip.y),
                clip.height
                    .map_or(bottom, |height| bottom.min(clip.y.saturating_add(height))),
            ),
        }
    }

    /// `rectangle` within the clip; `None` when nothing of it is.
    fn clipped(&self, rectangle: DotRect) -> Option<DotRect> {
        let mut left = rectangle.x;
        let mut right = rectangle.x.saturating_add(rectangle.width);
        let (top, bottom) = self.rows(rectangle.y, rectangle.y.saturating_add(rectangle.height));
        if let Some(clip) = self.clip {
            left = left.max(clip.x);
            right = right.min(clip.x.saturating_add(clip.width));
        }
        (left < right && top < bottom).then_some(DotRect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }
}

/// A rectangle of whole dots from the page's corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DotRect {
    /// Its left edge.
    pub x: i64,
    /// Its top edge.
    pub y: i64,
    /// Its width.
    pub width: i64,
    /// Its height.
    pub height: i64,
}

/// The box a [`BitmapText`] is clipped to, in whole dots from the page's
/// corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DotClip {
    /// Its left edge.
    pub x: i64,
    /// Its top edge.
    pub y: i64,
    /// Its width.
    pub width: i64,
    /// Its height; `None`, left out of the JSON form, for an `auto-height`
    /// frame, whose text v5 does not clip below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<i64>,
}

/// One character of a [`BitmapText`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BitmapCell {
    /// The dot its top-left bit starts at, from the page's left edge.
    pub x: i64,
    /// The dot its top-left bit starts at, from the page's top edge.
    pub y: i64,
    /// Its eight rows, top first, the least significant bit leftmost, as
    /// font8x8 gives them.
    pub rows: [u8; 8],
}
