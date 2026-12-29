// SPDX-License-Identifier: AGPL-3.0-or-later
//! SVG pages from page scenes (story E4-29).
//!
//! [`write_svg`] writes one SVG for one [`PageScene`]: the page as editable
//! vectors, sized in millimetres, which a design tool opens as shapes,
//! paths and images, and which mb-studio's import reads its codes back
//! from. Nothing in it is fetched or run: no script, no reference outside
//! the file, and no markup a placed SVG held.
//!
//! # How a scene becomes an SVG
//!
//! - **Size.** The root `<svg>` is the scene's bleed box
//!   ([`PageScene::bleed_box`]): its `width` and `height` in millimetres,
//!   its `viewBox` the bleed box in millimetres, the trim's corner at the
//!   origin, as mb-studio's export writes a page (`formats/svg-export.ts`).
//!   Every length and coordinate is written to the nanometre, the scene's
//!   own precision, without trailing zeros. A round trim is not clipped,
//!   where today's export clips a round page to it: the bleed shows, as in
//!   the PDF backend, so that a design tool keeps it.
//! - **Background.** The scene's background paint fills the bleed box,
//!   under every item, as a `<rect data-mb="background">`.
//! - **Opacity.** Each item at the top of the scene, an element's group, is
//!   the compositing unit (decision 9 of the E4 stories, after story
//!   E4-04's review): its `<g>` carries the element's alpha, the alpha
//!   each of its items carries, as `opacity`, so that the fill and the
//!   outline of a translucent shape, or two of its glyphs, do not darken
//!   where they cross, as on the canvas, in v5, in today's export and in
//!   the PDF backend. An opaque element's `<g>` has none, and an element at
//!   alpha 0 is not written. A v6 group is never a `<g>`: its opacity is
//!   already in its elements' alpha. A placed SVG's own group opacity
//!   ([`Group::opacity`](crate::scene::Group::opacity), story E4-07) is the
//!   `opacity` of a `<g>` inside its element's, as SVG composites it. A
//!   colour's own alpha is the `fill-opacity`, `stroke-opacity` or
//!   `stop-opacity` of what it paints.
//! - **Groups.** A group is a `<g>` with its transform, an element's
//!   rotation as `rotate`, in degrees about the centre of its box, so that a
//!   design tool shows the turn, or the matrix of an image a placed SVG
//!   embeds as `matrix`, then its clip, in its items' coordinates. A
//!   rectangle or a path clip is a `clipPath`; an intersection, its clips on
//!   `<g>`s one inside the other; a union of rectangles and paths, one
//!   `clipPath` of them all; any other union of more than one clip, or one
//!   with an even-odd path, a `mask` filled in white where any of them
//!   keeps, since librsvg reads the `clip-rule` of a clip path's first
//!   child alone; a clip that keeps
//!   nothing, a union of none, leaves its group out. A group that needs no
//!   attribute and holds one item is that item.
//! - **Shapes** are the SVG element of their kind, so that a design tool
//!   edits them as such: a rectangle as a `<rect>` with its corners'
//!   `rx` and `ry`, an ellipse as an `<ellipse>`, each inset by half its
//!   outline as [`Shape::outline`](crate::scene::Shape::outline) insets it,
//!   a line as a `<line>`, a triangle and a polygon as a `<polygon>`, a path
//!   and a code's modules as a `<path>`. Each is filled with its fill rule,
//!   then stroked with its width, caps, joins, miter limit and dashes. A
//!   dash pattern that adds up to no length is drawn solid, as SVG draws it.
//! - **Paints.** A colour is written `#rrggbb`, and black `black`, as
//!   today's export writes a code. A gradient is a `linearGradient` or a
//!   `radialGradient` in `userSpaceOnUse` units from the scene's page-space
//!   points (decision 18 of the E4 stories): a linear one from its start to
//!   its end, a radial one, whose ellipse is a circle for every gradient of
//!   the document, by its centre, radius and focus, and any other ellipse
//!   as the unit circle mapped by its `gradientTransform`. Its spread is its
//!   `spreadMethod`. Between two stops whose colours and alphas both differ,
//!   seven stops more hold the colour and the alpha that straight mixing
//!   gives there, as today's export writes them (story E4-50), so that a
//!   renderer that mixes premultiplied draws the same gradient. A gradient
//!   without stops paints nothing, one with a single stop is that stop's
//!   colour, and one whose ends coincide or whose ellipse is flat is its
//!   last stop's colour, as SVG paints it. A pattern is a `<pattern>` in
//!   `userSpaceOnUse` units, its tile filled with its background and its
//!   marks drawn over it in its foreground.
//! - **Images** are `<image>`s of a data URL of their bytes, a PNG or a
//!   JPEG whose bytes begin as one, encoded again from those bytes, so that
//!   the URL never holds anything else. The whole image is placed where the
//!   scene's crop places it, seen through a nested `<svg>` viewport over
//!   the crop's target within the element's box, whose `viewBox` is that
//!   part of the image in its pixels, in a `<g>` clipped to the same box:
//!   Inkscape 1.4 does not clip a nested viewport to itself. An image the
//!   page draws more than once is defined once in `<defs>` and drawn with
//!   `<use>`.
//! - **Placed SVGs** are written as the scene holds them, the shapes,
//!   paths, groups and images the scene read from their usvg tree, never as
//!   their own markup: their scripts, links, styles and references are not
//!   in the scene, so they cannot be in the SVG.
//! - **Codes.** A barcode's or a QR code's group carries the `data-mb`
//!   markers today's export writes and today's import reads back
//!   (`formats/svg-export.ts`, `formats/imports.ts`): `data-mb="qr"` or
//!   `data-mb="barcode"`, its data in `data-mb-data`, the template
//!   expression it came from in `data-mb-template` when
//!   [`SvgSources::template`] gives it, and a QR code's
//!   `data-mb-error-correction`, `data-mb-quiet-zone` and
//!   `data-mb-fit-to-box`, or a barcode's `data-mb-symbology` (`upca` for
//!   UPC-A) and `data-mb-human-readable`. Data that XML cannot hold, such
//!   as a control character, is left out, with its template. Its modules
//!   are one `<path>`; a barcode's human-readable line is drawn as the
//!   scene holds it, as bitmap text (below), not as a `<text>`.
//! - **Bitmap text** ([`BitmapText`](crate::scene::BitmapText)): the dots
//!   its [`rectangles`](crate::scene::BitmapText::rectangles) light, each
//!   at its size in micrometres on the grid of the dpi its
//!   [`dot`](crate::scene::BitmapText::dot) was laid out at, as one
//!   `<path>` filled in its colour, by bands of rows.
//! - **Glyph runs** are filled as their glyphs' outlines
//!   ([`GlyphOutlines`](crate::scene::GlyphOutlines)), from the face the
//!   layout read, one `<path>` in the run's colour, until story E4-30
//!   writes them as `<text>` where the export asks for it. A build without
//!   the `text-layout` feature cannot write a page with a glyph run.
//! - **Spot colours** are drawn in their colour, their swatch's.
//!
//! # Determinism
//!
//! The same scene and sources give the same bytes: each id is `mb-`, the
//! first eight hex digits of the SHA-256 of the page as written with a
//! mark in their place and `-`, so that two pages inlined in one document
//! share none, then a letter for its kind and a number in the order the
//! page first uses it; nothing else, such as a date, is written.
//!
//! The module needs no fork: the crate archive has it, without the glyph
//! runs of the text layout.

mod paint;
mod resources;
mod write;
mod xml;

use std::fmt;

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::layout::TextEngine;
use crate::model::{Page, StudioDocument};
use crate::scene::PageScene;
use crate::store::ResourceStore;
use resources::Resources;

/// Where a page's resources come from: the document its scene was built
/// from, the resource store the scene read, and the text engine that laid
/// its text out (`SceneOptions::text`, story E4-12); and the page its
/// codes' template expressions come from.
#[derive(Debug, Clone, Copy)]
pub struct SvgSources<'a> {
    /// The document the scene was built from, whose resources its images
    /// and glyph runs name by hash.
    pub document: &'a StudioDocument,
    /// The resource store that holds the bytes the document leaves out, as
    /// the scene was built with it (`SceneOptions::store`).
    pub store: Option<&'a ResourceStore>,
    /// The text engine that laid the scene's text out, whose faces the
    /// glyph runs are drawn from. `None`, or an engine that does not hold a
    /// run's face: the face is read again from the document's resource.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    pub text: Option<&'a TextEngine>,
    /// The page as the template holds it, before a record filled it: each
    /// code whose data there holds a template expression (`{{`) is written
    /// with that data in its `data-mb-template`, as today's export writes
    /// it, so that an import can make the code a template's again. Its
    /// elements are matched to the scene's by their index, the scene's
    /// [`Group::element`](crate::scene::Group::element). `None`: no
    /// `data-mb-template`.
    pub template: Option<&'a Page>,
}

impl<'a> SvgSources<'a> {
    /// The resources of `document` alone, without a store, a text engine or
    /// a template.
    #[must_use]
    pub fn new(document: &'a StudioDocument) -> Self {
        Self {
            document,
            store: None,
            #[cfg(all(feature = "text-layout", mb_studio_forks))]
            text: None,
            template: None,
        }
    }
}

/// Why an SVG could not be written. Internal: the engine maps these codes
/// to its own when it exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SvgErrorCode {
    /// The page's size, its bleed included, is not a size a page can have:
    /// not above 0, or not finite.
    PageSize,
    /// The bytes of an image, or of a glyph run's face, are neither in the
    /// document's `dataBase64`, nor in the resource store, nor, for a face,
    /// in the text engine.
    ResourceMissing,
    /// An image is not a PNG or a JPEG whose bytes begin as one, or a glyph
    /// run's face cannot be read, or this build, without the `text-layout`
    /// feature, cannot draw a glyph run.
    Resource,
}

impl SvgErrorCode {
    /// The code, such as `svg.resource`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PageSize => "svg.page_size",
            Self::ResourceMissing => "svg.resource_missing",
            Self::Resource => "svg.resource",
        }
    }

    /// A fixed English sentence for the code, which never holds document
    /// data.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::PageSize => "The page is not a size an SVG can have.",
            Self::ResourceMissing => "An image's or a font's bytes are not available.",
            Self::Resource => "An image or a font cannot be read.",
        }
    }
}

impl fmt::Display for SvgErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why an SVG could not be written: a code and, where it is known, the
/// index in the page's `elements` of the element it is about. Never
/// document data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SvgError {
    /// What is wrong.
    pub code: SvgErrorCode,
    /// The index of the element the error is about.
    pub element: Option<usize>,
}

impl fmt::Display for SvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.code.message())?;
        match self.element {
            Some(element) => write!(f, " (element {element})"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for SvgError {}

/// The SVG of the page of `scene`, whose resources come from `sources`, as
/// UTF-8 text.
///
/// # Errors
///
/// An [`SvgError`] when the page's size is not a page's
/// ([`SvgErrorCode::PageSize`]), or the bytes of an image or a face it draws
/// are not available ([`SvgErrorCode::ResourceMissing`]) or cannot be read
/// ([`SvgErrorCode::Resource`]).
pub fn write_svg(scene: &PageScene, sources: &SvgSources<'_>) -> Result<String, SvgError> {
    let bleed = scene.bleed_box();
    let sized = |side: f64| side > 0.0 && side.is_finite();
    if !(sized(bleed.width) && sized(bleed.height) && bleed.x.is_finite() && bleed.y.is_finite()) {
        return Err(SvgError {
            code: SvgErrorCode::PageSize,
            element: None,
        });
    }
    let resources = Resources::read(scene, sources)?;
    Ok(write::page(scene, sources, &resources))
}
