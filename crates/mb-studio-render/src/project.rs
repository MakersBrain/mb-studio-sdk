// SPDX-License-Identifier: AGPL-3.0-or-later
//! The projection of one page of a v6 document onto the v5 document that
//! today's renderer draws (story E3-01 of mb-studio's
//! `docs/stories/e3-editor-v6.md`), so that the engine previews, exports and
//! prints v6 with the dots the editor prints today until E4 builds the scene.
//! E4 replaces it; C2 deletes the form the local agent and the cloud take.
//!
//! [`project_page`] writes what mb-studio's `toThermalDocument` and
//! `toSdkDocument` write (`packages/studio-editor/src/engine/sdk-document.ts`,
//! `sdkDocument`), read from the v6 document instead of the editor's v4
//! model:
//!
//! - **Media.** The page's size, its round trim, zones and background (a
//!   solid paint); the profile's `dpi`, or [`ProjectOptions::dpi`] for a
//!   profile without one; the profile's `media.printableBounds`, the whole
//!   page when it has none; and `continuous` when the profile has
//!   `media.continuous`. v6 has no orientation, as the size implies it: a
//!   page wider than high is `landscape`, any other `portrait`. The renderer
//!   reads neither the orientation nor the shape.
//! - **Elements**, in array order, with the index as v5 `zOrder`. A group's
//!   `children` become v5 `children` and each child's `groupId`. A group is
//!   written at 0, 0 without rotation, as the editor writes it, since v6 and
//!   v5 both place children on the page. `visible` and `locked` are written
//!   with the groups applied (a hidden group hides its children), as the
//!   editor writes them; the opacity in permille, left out when opaque; the
//!   element's own zone, which v5 inherits from its groups as v6 does. An
//!   SVG, or an image whose `fit` is `contain`, keeps its aspect, as the
//!   editor letterboxes them.
//! - **Colours.** A swatch reference becomes the swatch's `color`; a literal
//!   keeps its hex value, in lower case and without its alpha, as the
//!   editor's `sdkColour` writes it. v5 prints no transparency but the
//!   element's opacity.
//! - **Text.** A text frame and its story become a v5 text element with the
//!   story's text, runs, size, letter spacing (left out when 0), alignment,
//!   colour, italic, underline and line height. A line height left out
//!   stays out: the v4 layout (E1 question 3). A font whose source is
//!   `builtin: bitmap-8x8` becomes `fontResource: null`, an outline font its
//!   resource. A run names its face only when it differs from the story's,
//!   as the editor writes runs. Text on a path prints straight, as thermal
//!   printing always has (`sdk-document.ts:250`).
//! - **Resources by hash.** Each resource the page uses, an image, an SVG or
//!   a font, is one v5 resource whose `id` and `sha256` are its SHA-256, so
//!   images and SVGs name their resource by hash. It carries the document's
//!   `dataBase64` where the document has it (a flat file); otherwise its
//!   `dataBase64` is empty, and
//!   [`Document::resolve_resources`](crate::v5::Document::resolve_resources)
//!   reads the bytes from the resource store (story E2-35). The projection
//!   reads no resource bytes but the header of a cropped image.
//! - **Raster settings.** The profile's `raster` (`auto` and 128 without
//!   one) becomes the `makersbrain.render:dither` extension. v5 dithers a
//!   whole page with one setting, so, as `sdk-document.ts:222-229` does, the
//!   image hint the editor prefers is merged in: the first image whose
//!   `rasterHint.dither` is `floyd-steinberg`, else `atkinson`, else
//!   `bayer`, else the first with a dither or threshold. Each image whose
//!   `rasterHint.invert` is set gets `{"invert": true}` in
//!   `makersbrain.render:images`. Other programs' extensions are kept.
//! - **Crops.** v6 reads an image's crop in permille of the source (E1
//!   question 4) and v5 in source pixels, so the projection reads the
//!   image's pixel size from its header and writes each edge of the crop,
//!   `x` and `x + width` (`y` and `y + height`), as the nearest whole pixel,
//!   halves rounded up, keeping at least one pixel of the image.
//! - **Data.** v5 `fields` are the data fields, with their labels, then the
//!   derived columns, as the editor lists them (`allFieldNames`).
//!
//! [`ProjectOptions::thermal`] chooses between the two forms the editor
//! writes: `toThermalDocument` for printing and for PNG and PDF export, which
//! draws a fitted QR code (`fitToBox`) as an SVG, and `toSdkDocument` for the
//! local agent and the cloud, which keeps it a native code
//! (`sdk-document.ts:113-120`, `:298-311`).
//!
//! What v5 cannot draw, the projection draws as the editor does, as an SVG
//! resource that the element, now a v5 `svg` element, names by hash (story
//! E3-02):
//!
//! - **Drawn shapes**, in both forms (`printsAsSvg` and
//!   `thermalSvgResource`, `engine/thermal-svg.ts:13-72`): every polygon,
//!   star and path; a rectangle, ellipse or triangle filled with a gradient
//!   or a pattern; a rectangle with rounded corners; and a rectangle,
//!   ellipse, triangle or line whose stroke is dashed or dotted, or a line
//!   whose cap is not `butt`. The drawing carries the element's opacity, so
//!   the v5 element has none (`sdk-document.ts:233-238`). The `drawing`
//!   module writes the editor's SVG text.
//! - **A fitted QR code that prints**, in the thermal form
//!   (`thermalQrResource`, `engine/thermal-qr.ts:15-40`): the QR code the
//!   editor's encoder (the npm `qrcode` package) makes, its modules snapped
//!   to printer dots, in black or white as the colour is dark or light, and
//!   the element keeps its aspect and its opacity. Too few dots for the
//!   modules and the quiet zone is [`ProjectErrorCode::QrTooSmall`], with
//!   the dots it needs in [`ProjectError::dots`]; data the encoder cannot
//!   hold is [`ProjectErrorCode::Qr`].
//!
//! The drawings come after the document's resources, in element order, each
//! once; a page without one writes no SVG resource of its own.
//!
//! What v5 cannot hold is refused with [`ProjectErrorCode::Unsupported`] and
//! the element's index, until E4: a stroke that is not a solid paint, a
//! page background that is not a solid paint, a text frame with an inset,
//! and a story whose alignment is `justify` or whose paragraphs set another
//! alignment or line height than its defaults.
//!
//! A line is the segment across the middle of its box (story E3-52), which
//! the editor writes as its `flatLineBox` and `drawingLineBox` do
//! (`core/geometry/line-geometry.ts`): a line v5 draws itself in a box of no
//! height, 1 or 2 µm high about the same centre, since v5 draws a line along
//! its box's diagonal; a drawn line whose box has no height in a box as tall
//! as its stroke, about the same centre, since v5 cuts a drawing to its box.
//!
//! A line or an unfilled shape whose stroke is 0 wide, or an unfilled shape
//! without a stroke, draws nothing in v6, while v5 refuses such a document.
//! The projection writes it hidden, with the narrowest stroke v5 accepts
//! (1 µm), so it still prints nothing.

mod drawing;
mod js;
mod qr;

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::io::Cursor;
use std::num::NonZeroU64;

use base64::Engine as _;
use serde_json::{Map, Value, json};

use crate::model::generated::{
    Bounds, ColorRef, Dither, Element, ElementErrorCorrection, ElementFit, ElementOverflow,
    ElementSymbology, ElementVerticalAlign, FontSource, ImageCrop, OutputProfile, Page,
    PageTrimShape, Paint, ParagraphSettingsAlign, Resource, Run, StoryDefaultsAlign, Stroke,
    StrokeDash, StudioDocument, Transform, UmPositive,
};
use crate::store::ResourceStore;
use crate::v5::document as v5;

/// How [`project_page`] projects a page.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProjectOptions<'a> {
    /// The resolution, in dots per inch, of a profile without `dpi`, which
    /// only `thermal` and `image` profiles must have. A profile's own `dpi`
    /// wins.
    pub dpi: Option<u16>,
    /// `true` for the form the editor prints and exports PNG and PDF with
    /// (`toThermalDocument`), which draws a fitted QR code; `false` for the
    /// form of the local agent and the cloud (`toSdkDocument`), which keeps
    /// it a native QR code.
    pub thermal: bool,
    /// The resource store that holds the bytes a document leaves out, as a
    /// package's `document.json` does. The projection reads it only for the
    /// header of a cropped image whose `dataBase64` the document does not
    /// hold.
    pub store: Option<&'a ResourceStore>,
}

/// Why [`project_page`] refused a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProjectErrorCode {
    /// No page of the document has the id the call gives.
    UnknownPage,
    /// No output profile of the document has the id the call gives.
    UnknownProfile,
    /// The profile has no `dpi`, and [`ProjectOptions::dpi`] gives none.
    NoDpi,
    /// v5 cannot draw the element, or the page's background, yet (see the
    /// module documentation): the engine's `render.unsupported` (story
    /// E3-21).
    Unsupported,
    /// A swatch, story, font or resource reference names nothing, which
    /// [`validate`](crate::model::validate) refuses.
    Reference,
    /// A cropped image's bytes are neither in the document nor in the store.
    ResourceMissing,
    /// A cropped image's header does not give its size.
    ImageSize,
    /// A value is outside what a v5 document holds.
    OutOfRange,
    /// A fitted QR code has fewer printer dots than its modules and quiet
    /// zone, one dot each; [`ProjectError::dots`] gives the dots it needs.
    QrTooSmall,
    /// A fitted QR code's data is empty or more than a QR code holds at its
    /// error correction level.
    Qr,
}

impl ProjectErrorCode {
    /// The code, such as `project.unsupported`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownPage => "project.unknown_page",
            Self::UnknownProfile => "project.unknown_profile",
            Self::NoDpi => "project.no_dpi",
            Self::Unsupported => "project.unsupported",
            Self::Reference => "project.reference",
            Self::ResourceMissing => "project.resource_missing",
            Self::ImageSize => "project.image_size",
            Self::OutOfRange => "project.out_of_range",
            Self::QrTooSmall => "render.qr_too_small",
            Self::Qr => "render.qr",
        }
    }

    /// A fixed English sentence for the code, which never holds document
    /// data. Internal: the engine maps these errors to its own (story E3-04).
    /// The sentence of [`QrTooSmall`](Self::QrTooSmall) holds the
    /// placeholder `{dots}`, for [`ProjectError::dots`].
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::UnknownPage => "The page is not in the document.",
            Self::UnknownProfile => "The output profile is not in the document.",
            Self::NoDpi => "The output profile has no resolution, and the call gives none.",
            Self::Unsupported => "The v5 renderer cannot draw this element.",
            Self::Reference => "A reference names nothing in the document.",
            Self::ResourceMissing => {
                "The bytes of a cropped image are neither in the document nor in the store."
            }
            Self::ImageSize => "The size of a cropped image cannot be read.",
            Self::OutOfRange => "A value is outside what a v5 document holds.",
            Self::QrTooSmall => {
                "This QR code needs at least {dots} printer dots. Enlarge it or shorten its data."
            }
            Self::Qr => "A QR code's data is not valid or is too long.",
        }
    }
}

impl fmt::Display for ProjectErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One reason [`project_page`] refused a page: a code and where, as indices
/// only, never document data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProjectError {
    /// What is wrong.
    pub code: ProjectErrorCode,
    /// The index of the page in `pages`, once the page is found.
    pub page: Option<usize>,
    /// The index of the element in the page's `elements`, when the error is
    /// on one element.
    pub element: Option<usize>,
    /// The printer dots a fitted QR code needs, for
    /// [`ProjectErrorCode::QrTooSmall`].
    pub dots: Option<u32>,
}

impl ProjectError {
    fn new(code: ProjectErrorCode) -> Self {
        Self {
            code,
            page: None,
            element: None,
            dots: None,
        }
    }

    /// The code's fixed sentence, with its placeholder.
    #[must_use]
    pub const fn message(&self) -> &'static str {
        self.code.message()
    }
}

impl fmt::Display for ProjectError {
    /// The code, its sentence with the dots in it, and where.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.code.message();
        match self.dots {
            Some(dots) => write!(
                f,
                "{}: {}",
                self.code,
                message.replace("{dots}", &dots.to_string())
            )?,
            None => write!(f, "{}: {message}", self.code)?,
        }
        match (self.page, self.element) {
            (Some(page), Some(element)) => write!(f, " (page {page}, element {element})"),
            (Some(page), None) => write!(f, " (page {page})"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for ProjectError {}

/// The v5 document that today's renderer draws for the page whose id is
/// `page`, printed through the output profile whose id is `profile` (see
/// the module documentation).
///
/// The document is not validated here: render it with the v5 functions,
/// which validate it, after
/// [`Document::resolve_resources`](crate::v5::Document::resolve_resources)
/// when its resources are in a store. It never panics, for a valid document
/// or any other.
///
/// # Errors
///
/// A [`ProjectError`] when the page or the profile is not in the document,
/// the resolution is unknown, an element is one v5 cannot draw, a reference
/// names nothing, a cropped image's size cannot be read, or a value does not
/// fit a v5 document.
pub fn project_page(
    document: &StudioDocument,
    page: &str,
    profile: &str,
    options: &ProjectOptions<'_>,
) -> Result<v5::Document, ProjectError> {
    let (page_index, page) = document
        .pages
        .iter()
        .enumerate()
        .find(|(_, candidate)| candidate.id.as_str() == page)
        .ok_or(ProjectError::new(ProjectErrorCode::UnknownPage))?;
    let profile = document
        .outputs
        .iter()
        .find(|candidate| candidate.id.as_str() == profile)
        .ok_or(ProjectError {
            page: Some(page_index),
            ..ProjectError::new(ProjectErrorCode::UnknownProfile)
        })?;
    Projection::new(document, page, page_index, options).document(profile)
}

/// The fields every element has, whatever its kind.
struct Base<'e> {
    id: &'e str,
    transform: &'e Transform,
    visible: bool,
    locked: bool,
    opacity: i64,
    constraints: Option<&'e crate::model::generated::Constraints>,
}

fn base(element: &Element) -> Base<'_> {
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
        } => Base {
            id,
            transform,
            visible: *visible,
            locked: *locked,
            opacity: opacity.0,
            constraints: constraints.as_ref(),
        },
    }
}

/// One page being projected.
struct Projection<'d> {
    document: &'d StudioDocument,
    page: &'d Page,
    page_index: usize,
    store: Option<&'d ResourceStore>,
    dpi: Option<u16>,
    /// The resolution the page is projected at, once known.
    output_dpi: u16,
    thermal: bool,
    /// The group that lists each element of the page among its children.
    parents: HashMap<&'d str, &'d str>,
    /// The page's elements by id.
    elements: HashMap<&'d str, &'d Element>,
    /// The hashes of the resources the page uses.
    used: BTreeSet<&'d str>,
    /// The ids of the inverted images, for `makersbrain.render:images`.
    inverted: Vec<&'d str>,
    /// The drawings the projection made, in element order: each one's
    /// SHA-256 and its SVG as base64.
    drawings: Vec<(String, String)>,
}

impl<'d> Projection<'d> {
    fn new(
        document: &'d StudioDocument,
        page: &'d Page,
        page_index: usize,
        options: &ProjectOptions<'d>,
    ) -> Self {
        let mut parents = HashMap::new();
        let mut elements = HashMap::new();
        for element in &page.elements {
            elements.insert(base(element).id, element);
            if let Element::Group { id, children, .. } = element {
                for child in children {
                    parents.entry(child.as_str()).or_insert(id.as_str());
                }
            }
        }
        Self {
            document,
            page,
            page_index,
            store: options.store,
            dpi: options.dpi,
            output_dpi: 0,
            thermal: options.thermal,
            parents,
            elements,
            used: BTreeSet::new(),
            inverted: Vec::new(),
            drawings: Vec::new(),
        }
    }

    fn error(&self, code: ProjectErrorCode, element: Option<usize>) -> ProjectError {
        ProjectError {
            code,
            page: Some(self.page_index),
            element,
            dots: None,
        }
    }

    fn document(mut self, profile: &'d OutputProfile) -> Result<v5::Document, ProjectError> {
        let dpi = match profile.dpi {
            Some(dpi) => u16::try_from(dpi)
                .ok()
                .filter(|dpi| *dpi > 0)
                .ok_or(self.error(ProjectErrorCode::OutOfRange, None))?,
            None => self
                .dpi
                .filter(|dpi| *dpi > 0)
                .ok_or(self.error(ProjectErrorCode::NoDpi, None))?,
        };
        self.output_dpi = dpi;
        let media = self.media(profile, dpi)?;
        let mut elements = Vec::with_capacity(self.page.elements.len());
        for (index, element) in self.page.elements.iter().enumerate() {
            elements.push(self.element(index, element)?);
        }
        let mut extensions: std::collections::BTreeMap<String, Value> = self
            .document
            .extensions
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect();
        extensions.insert("makersbrain.render:dither".into(), self.dither(profile));
        if !self.inverted.is_empty() {
            let images: Map<String, Value> = self
                .inverted
                .iter()
                .map(|id| ((*id).to_owned(), json!({"invert": true})))
                .collect();
            extensions.insert("makersbrain.render:images".into(), Value::Object(images));
        }
        Ok(v5::Document {
            version: v5::DOCUMENT_VERSION,
            name: self.document.title.to_string(),
            media,
            coordinate_system: v5::CoordinateSystem {
                unit: v5::Unit::Micrometre,
                origin: v5::Origin::TopLeft,
                rounding: v5::Rounding::HalfAwayFromZero,
            },
            elements,
            resources: self.resources(),
            fields: self.fields(),
            extensions,
        })
    }

    fn media(&self, profile: &'d OutputProfile, dpi: u16) -> Result<v5::Media, ProjectError> {
        let width = self.positive(&self.page.size.width, None)?;
        let height = self.positive(&self.page.size.height, None)?;
        let profile_media = profile.media.as_ref();
        let printable_bounds = match profile_media.and_then(|media| media.printable_bounds.as_ref())
        {
            Some(bounds) => self.bounds(bounds)?,
            None => v5::Bounds {
                x: 0,
                y: 0,
                width,
                height,
            },
        };
        let background = match &self.page.background {
            None => None,
            Some(Paint::Solid { color }) => Some(self.colour(color, None)?),
            Some(_) => return Err(self.error(ProjectErrorCode::Unsupported, None)),
        };
        let mut zones = Vec::with_capacity(self.page.zones.len());
        for zone in &self.page.zones {
            zones.push(v5::Zone {
                id: zone.id.to_string(),
                bounds: self.bounds(&zone.bounds)?,
                clone_of: zone.clone_of.as_ref().map(ToString::to_string),
            });
        }
        let round = self
            .page
            .trim
            .as_ref()
            .is_some_and(|trim| trim.shape == PageTrimShape::Round);
        Ok(v5::Media {
            width,
            height,
            unit: v5::Unit::Micrometre,
            dpi,
            orientation: if width > height {
                v5::Orientation::Landscape
            } else {
                v5::Orientation::Portrait
            },
            printable_bounds,
            shape: if round {
                v5::MediaShape::Round
            } else {
                v5::MediaShape::Rectangle
            },
            continuous: profile_media.is_some_and(|media| media.continuous.is_some()),
            zones,
            background,
        })
    }

    fn element(&mut self, index: usize, element: &'d Element) -> Result<v5::Element, ProjectError> {
        let unsupported = self.error(ProjectErrorCode::Unsupported, Some(index));
        let contained = match element {
            Element::Svg { .. } => true,
            Element::Image { fit, .. } => *fit == ElementFit::Contain,
            _ => false,
        };
        let mut common = self.common(index, element, contained)?;
        if let Element::Line { stroke, .. } = element {
            common.transform =
                drawing::line_box(common.transform, stroke.width.0, drawing::drawn(element));
        }
        if let Some(svg) = self.drawing(index, element, &common.transform)? {
            // The drawing carries the opacity (`sdk-document.ts:233-238`).
            common.opacity_permille = None;
            return Ok(v5::Element::Svg {
                common,
                resource: self.drawn(svg),
            });
        }
        Ok(match element {
            Element::Text {
                story,
                overflow,
                vertical_align,
                inset,
                ..
            } => {
                if inset.0 != 0 {
                    return Err(unsupported);
                }
                self.text(index, common, story.as_str(), *overflow, *vertical_align)?
            }
            Element::Image {
                id,
                resource,
                crop,
                raster_hint,
                ..
            } => {
                let resource = self.resource(resource.as_str(), index)?;
                let crop = match crop {
                    Some(crop) => Some(self.crop(resource, crop, index)?),
                    None => None,
                };
                if raster_hint.as_ref().is_some_and(|hint| hint.invert) {
                    self.inverted.push(id.as_str());
                }
                v5::Element::Image {
                    common,
                    resource: resource.sha256.to_string(),
                    crop,
                }
            }
            Element::Svg { resource, .. } => v5::Element::Svg {
                common,
                resource: self.resource(resource.as_str(), index)?.sha256.to_string(),
            },
            Element::Line { stroke, .. } => {
                let (width, colour) = self.stroke(stroke, index)?;
                let stroke_width = if width > 0 {
                    width
                } else {
                    common.visible = false;
                    1
                };
                v5::Element::Line {
                    common,
                    stroke_width,
                    stroke_color: Some(colour),
                }
            }
            Element::Rectangle { fill, stroke, .. } => {
                let shape = self.shape(index, &mut common, fill.as_ref(), stroke.as_ref())?;
                v5::Element::Rectangle {
                    common,
                    stroke_width: shape.stroke_width,
                    fill: shape.fill,
                    fill_color: shape.fill_color,
                    stroke_color: shape.stroke_color,
                }
            }
            Element::Ellipse { fill, stroke, .. } => {
                let shape = self.shape(index, &mut common, fill.as_ref(), stroke.as_ref())?;
                v5::Element::Ellipse {
                    common,
                    stroke_width: shape.stroke_width,
                    fill: shape.fill,
                    fill_color: shape.fill_color,
                    stroke_color: shape.stroke_color,
                }
            }
            Element::Triangle { fill, stroke, .. } => {
                let shape = self.shape(index, &mut common, fill.as_ref(), stroke.as_ref())?;
                v5::Element::Triangle {
                    common,
                    stroke_width: shape.stroke_width,
                    fill: shape.fill,
                    fill_color: shape.fill_color,
                    stroke_color: shape.stroke_color,
                }
            }
            // Always drawn, above.
            Element::Polygon { .. } | Element::Star { .. } | Element::Path { .. } => {
                return Err(unsupported);
            }
            Element::Barcode {
                data,
                symbology,
                human_readable,
                color,
                ..
            } => v5::Element::Barcode {
                common,
                data: data.to_string(),
                symbology: match symbology {
                    ElementSymbology::Code128 => v5::BarcodeSymbology::Code128,
                    ElementSymbology::Ean13 => v5::BarcodeSymbology::Ean13,
                    ElementSymbology::UpcA => v5::BarcodeSymbology::UpcA,
                    ElementSymbology::Code39 => v5::BarcodeSymbology::Code39,
                },
                human_readable: *human_readable,
                color: self.optional_colour(color.as_ref(), index)?,
            },
            Element::QrCode {
                data,
                error_correction,
                fit_to_box,
                quiet_zone,
                color,
                ..
            } => {
                // The editor draws a fitted QR code that prints as an SVG on
                // the print path only (`sdk-document.ts:298-311`), keeping
                // its aspect.
                if self.thermal && *fit_to_box && common.visible {
                    let resource = self.fitted_qr(
                        index,
                        &common,
                        data.as_str(),
                        *error_correction,
                        *quiet_zone,
                        color.as_ref(),
                    )?;
                    common.constraints = Some(v5::Constraints {
                        preserve_aspect: true,
                        zone: common
                            .constraints
                            .take()
                            .and_then(|constraints| constraints.zone),
                    });
                    return Ok(v5::Element::Svg { common, resource });
                }
                v5::Element::QrCode {
                    common,
                    data: data.to_string(),
                    error_correction: match error_correction {
                        ElementErrorCorrection::L => v5::QrCorrection::L,
                        ElementErrorCorrection::M => v5::QrCorrection::M,
                        ElementErrorCorrection::Q => v5::QrCorrection::Q,
                        ElementErrorCorrection::H => v5::QrCorrection::H,
                    },
                    quiet_zone: u8::try_from(*quiet_zone)
                        .map_err(|_| self.error(ProjectErrorCode::OutOfRange, Some(index)))?,
                    color: self.optional_colour(color.as_ref(), index)?,
                }
            }
            Element::Group { children, .. } => v5::Element::Group {
                common,
                children: children.iter().map(ToString::to_string).collect(),
            },
        })
    }

    /// The fields of `sdk-document.ts`'s `common`.
    fn common(
        &self,
        index: usize,
        element: &'d Element,
        contained: bool,
    ) -> Result<v5::Common, ProjectError> {
        let own = base(element);
        let range = self.error(ProjectErrorCode::OutOfRange, Some(index));
        let width = self.positive(&own.transform.width, Some(index))?;
        let height = self.positive(&own.transform.height, Some(index))?;
        // The editor writes a group at 0, 0, unrotated: its children are
        // placed on the page, and v5 would move them with the group.
        let transform = if matches!(element, Element::Group { .. }) {
            v5::Transform {
                x: 0,
                y: 0,
                width,
                height,
                rotation_millidegrees: 0,
            }
        } else {
            v5::Transform {
                x: own.transform.x.0,
                y: own.transform.y.0,
                width,
                height,
                rotation_millidegrees: i32::try_from(own.transform.rotation.0)
                    .map_err(|_| range)?,
            }
        };
        let (visible, locked) = self.effective(&own);
        let constraints = (own.constraints.is_some() || contained).then(|| v5::Constraints {
            preserve_aspect: contained
                || own
                    .constraints
                    .and_then(|constraints| constraints.preserve_aspect)
                    == Some(true),
            zone: own
                .constraints
                .and_then(|constraints| constraints.zone.as_ref())
                .map(ToString::to_string),
        });
        let opacity = own.opacity.clamp(0, 1000);
        Ok(v5::Common {
            id: own.id.to_owned(),
            transform,
            z_order: i32::try_from(index).map_err(|_| range)?,
            visible,
            locked,
            group_id: self.parents.get(own.id).map(|group| (*group).to_owned()),
            constraints,
            opacity_permille: u16::try_from(opacity).ok().filter(|value| *value < 1000),
        })
    }

    /// The element's visibility and locking with its groups applied: a
    /// hidden group hides its children and a locked one locks them.
    fn effective(&self, own: &Base<'_>) -> (bool, bool) {
        let (mut visible, mut locked) = (own.visible, own.locked);
        let mut current = own.id;
        // Bounded by the number of elements, so a cycle of groups ends.
        for _ in 0..self.page.elements.len() {
            let Some(group) = self
                .parents
                .get(current)
                .and_then(|id| self.elements.get(id))
            else {
                break;
            };
            let group = base(group);
            visible &= group.visible;
            locked |= group.locked;
            current = group.id;
        }
        (visible, locked)
    }

    fn text(
        &mut self,
        index: usize,
        common: v5::Common,
        story: &str,
        overflow: ElementOverflow,
        vertical_align: ElementVerticalAlign,
    ) -> Result<v5::Element, ProjectError> {
        let unsupported = self.error(ProjectErrorCode::Unsupported, Some(index));
        let story = self
            .document
            .stories
            .iter()
            .find(|candidate| candidate.id.as_str() == story)
            .ok_or(self.error(ProjectErrorCode::Reference, Some(index)))?;
        let defaults = &story.defaults;
        let align = match defaults.align {
            None | Some(StoryDefaultsAlign::Left) => "left",
            Some(StoryDefaultsAlign::Center) => "center",
            Some(StoryDefaultsAlign::Right) => "right",
            Some(StoryDefaultsAlign::Justify) => return Err(unsupported),
        };
        // v5 sets every paragraph of a text alike.
        for paragraph in &story.paragraphs {
            let paragraph_align = paragraph.align.map(|value| match value {
                ParagraphSettingsAlign::Left => "left",
                ParagraphSettingsAlign::Center => "center",
                ParagraphSettingsAlign::Right => "right",
                ParagraphSettingsAlign::Justify => "justify",
            });
            if paragraph_align.is_some_and(|value| value != align)
                || paragraph
                    .line_height
                    .is_some_and(|value| Some(value) != defaults.line_height)
            {
                return Err(unsupported);
            }
        }
        let face = self.face(defaults.font.as_str(), index)?;
        let runs = if story.runs.is_empty() {
            None
        } else {
            let mut runs = Vec::with_capacity(story.runs.len());
            for run in &story.runs {
                runs.push(self.run(run, &face, index)?);
            }
            Some(runs)
        };
        Ok(v5::Element::Text {
            common,
            text: story.text.to_string(),
            font_resource: face,
            font_size: self.positive(&defaults.size, Some(index))?,
            horizontal_align: match align {
                "center" => v5::HorizontalAlign::Center,
                "right" => v5::HorizontalAlign::Right,
                _ => v5::HorizontalAlign::Left,
            },
            vertical_align: match vertical_align {
                ElementVerticalAlign::Top => v5::VerticalAlign::Top,
                ElementVerticalAlign::Middle => v5::VerticalAlign::Middle,
                ElementVerticalAlign::Bottom => v5::VerticalAlign::Bottom,
            },
            overflow: match overflow {
                ElementOverflow::NoWrap => v5::TextOverflow::NoWrap,
                ElementOverflow::WordWrap => v5::TextOverflow::WordWrap,
                ElementOverflow::Clip => v5::TextOverflow::Clip,
                ElementOverflow::ShrinkToFit => v5::TextOverflow::ShrinkToFit,
                ElementOverflow::AutoHeight => v5::TextOverflow::AutoHeight,
            },
            color: self.optional_colour(defaults.color.as_ref(), index)?,
            letter_spacing: defaults
                .letter_spacing
                .map(|spacing| spacing.0)
                .filter(|spacing| *spacing != 0),
            line_height_permille: defaults
                .line_height
                .map(u32::try_from)
                .transpose()
                .map_err(|_| self.error(ProjectErrorCode::OutOfRange, Some(index)))?,
            font_style: (defaults.italic == Some(true)).then_some(v5::FontStyle::Italic),
            underline: (defaults.underline == Some(true)).then_some(true),
            runs,
        })
    }

    /// A run as `sdkRuns` writes it: its face only when it is not the
    /// story's, and each setting it has.
    fn run(
        &mut self,
        run: &'d Run,
        story_face: &Option<String>,
        index: usize,
    ) -> Result<v5::TextRun, ProjectError> {
        let font_resource = match &run.font {
            Some(font) => {
                let face = self.face(font.as_str(), index)?;
                (face != *story_face).then_some(face)
            }
            None => None,
        };
        Ok(v5::TextRun {
            text: run.text.to_string(),
            font_resource,
            font_size: run
                .size
                .as_ref()
                .map(|size| self.positive(size, Some(index)))
                .transpose()?,
            color: self.optional_colour(run.color.as_ref(), index)?,
            font_style: run.italic.map(|italic| {
                if italic {
                    v5::FontStyle::Italic
                } else {
                    v5::FontStyle::Normal
                }
            }),
            underline: run.underline,
            letter_spacing: run.letter_spacing.map(|spacing| spacing.0),
        })
    }

    /// The v5 face of a font: `None`, the built-in bitmap face, or the hash
    /// of its resource.
    fn face(&mut self, font: &str, index: usize) -> Result<Option<String>, ProjectError> {
        let font = self
            .document
            .fonts
            .iter()
            .find(|candidate| candidate.id.as_str() == font)
            .ok_or(self.error(ProjectErrorCode::Reference, Some(index)))?;
        match &font.source {
            FontSource::Builtin(_) => Ok(None),
            FontSource::Resource(hash) => Ok(Some(
                self.resource(hash.as_str(), index)?.sha256.to_string(),
            )),
        }
    }

    /// The resource with this hash, which the page then uses.
    fn resource(&mut self, hash: &str, index: usize) -> Result<&'d Resource, ProjectError> {
        let resource = self
            .document
            .resources
            .iter()
            .find(|candidate| candidate.sha256.as_str() == hash)
            .ok_or(self.error(ProjectErrorCode::Reference, Some(index)))?;
        self.used.insert(resource.sha256.as_str());
        Ok(resource)
    }

    /// The crop in the source pixels v5 reads (E1 question 4).
    fn crop(
        &self,
        resource: &Resource,
        crop: &ImageCrop,
        index: usize,
    ) -> Result<v5::Bounds, ProjectError> {
        let (width, height) = self.image_size(resource, index)?;
        let (x, crop_width) = crop_axis(crop.x.0, crop.width, width);
        let (y, crop_height) = crop_axis(crop.y.0, crop.height, height);
        Ok(v5::Bounds {
            x,
            y,
            width: crop_width,
            height: crop_height,
        })
    }

    /// An image's size in pixels, from its header alone: in the store when
    /// it holds the bytes, else in the document's `dataBase64`.
    fn image_size(&self, resource: &Resource, index: usize) -> Result<(u32, u32), ProjectError> {
        let size = if let Some(stored) = self
            .store
            .and_then(|store| store.get(resource.sha256.as_str()))
        {
            header_size(&stored.bytes)
        } else if let Some(data) = resource
            .data_base64
            .as_deref()
            .filter(|data| !data.is_empty())
        {
            // An empty `dataBase64` leaves the bytes out, as an absent one
            // does: the page sends a resource that way when the store holds it.
            base64_header_size(data)
        } else {
            return Err(self.error(ProjectErrorCode::ResourceMissing, Some(index)));
        };
        size.ok_or(self.error(ProjectErrorCode::ImageSize, Some(index)))
    }

    /// A solid stroke's width and colour. A dashed or dotted one is drawn;
    /// one that is not a solid paint waits for E4.
    fn stroke(&self, stroke: &Stroke, index: usize) -> Result<(i64, String), ProjectError> {
        let Paint::Solid { color } = &stroke.paint else {
            return Err(self.error(ProjectErrorCode::Unsupported, Some(index)));
        };
        if stroke.dash != StrokeDash::Solid {
            return Err(self.error(ProjectErrorCode::Unsupported, Some(index)));
        }
        Ok((stroke.width.0, self.colour(color, Some(index))?))
    }

    /// The v5 fields of a rectangle, ellipse or triangle the SDK draws
    /// itself: a solid fill and a solid stroke. A shape that draws nothing
    /// is hidden (see the module documentation).
    fn shape(
        &self,
        index: usize,
        common: &mut v5::Common,
        fill: Option<&Paint>,
        stroke: Option<&Stroke>,
    ) -> Result<NativeShape, ProjectError> {
        let fill_color = match fill {
            None => None,
            Some(Paint::Solid { color }) => Some(self.colour(color, Some(index))?),
            Some(_) => return Err(self.error(ProjectErrorCode::Unsupported, Some(index))),
        };
        let (stroke_width, stroke_color) = match stroke {
            None => (0, None),
            Some(stroke) => {
                let (width, colour) = self.stroke(stroke, index)?;
                (width, Some(colour))
            }
        };
        let fill = fill_color.is_some();
        let stroke_width = if fill || stroke_width > 0 {
            stroke_width
        } else {
            common.visible = false;
            1
        };
        Ok(NativeShape {
            fill,
            fill_color,
            stroke_width,
            stroke_color,
        })
    }

    fn optional_colour(
        &self,
        colour: Option<&ColorRef>,
        index: usize,
    ) -> Result<Option<String>, ProjectError> {
        colour
            .map(|colour| self.colour(colour, Some(index)))
            .transpose()
    }

    /// `#rrggbb`, as `sdkColour` writes a colour: a swatch's colour, or the
    /// literal without its alpha, in lower case.
    fn colour(&self, colour: &ColorRef, index: Option<usize>) -> Result<String, ProjectError> {
        let hex = match colour {
            ColorRef::HexAlpha(hex) => hex.as_str(),
            ColorRef::SwatchRef { swatch } => self
                .document
                .swatches
                .iter()
                .find(|candidate| candidate.id == *swatch)
                .map(|swatch| swatch.color.as_str())
                .ok_or(self.error(ProjectErrorCode::Reference, index))?,
        };
        hex.get(..7)
            .filter(|hex| v5::is_hex_colour(hex))
            .map(str::to_ascii_lowercase)
            .ok_or(self.error(ProjectErrorCode::OutOfRange, index))
    }

    fn positive(&self, value: &UmPositive, index: Option<usize>) -> Result<i64, ProjectError> {
        i64::try_from(value.0.get()).map_err(|_| self.error(ProjectErrorCode::OutOfRange, index))
    }

    fn bounds(&self, bounds: &Bounds) -> Result<v5::Bounds, ProjectError> {
        Ok(v5::Bounds {
            x: bounds.x.0,
            y: bounds.y.0,
            width: self.positive(&bounds.width, None)?,
            height: self.positive(&bounds.height, None)?,
        })
    }

    /// `makersbrain.render:dither`: the profile's raster, with the image
    /// hint the editor prefers merged in (`mergeDither`).
    fn dither(&self, profile: &OutputProfile) -> Value {
        let (mut algorithm, mut threshold) = profile
            .raster
            .as_ref()
            .map_or((Dither::Auto, 128), |raster| {
                (raster.dither, raster.threshold.0)
            });
        let hints: Vec<_> = self
            .page
            .elements
            .iter()
            .filter_map(|element| match element {
                Element::Image {
                    raster_hint: Some(hint),
                    ..
                } if hint.dither.is_some() || hint.threshold.is_some() => Some(hint),
                _ => None,
            })
            .collect();
        let preferred = [Dither::FloydSteinberg, Dither::Atkinson, Dither::Bayer]
            .into_iter()
            .find_map(|wanted| hints.iter().find(|hint| hint.dither == Some(wanted)))
            .or(hints.first());
        if let Some(hint) = preferred {
            algorithm = hint.dither.unwrap_or(algorithm);
            threshold = hint.threshold.map_or(threshold, |value| value.0);
        }
        json!({"algorithm": algorithm.to_string(), "threshold": threshold})
    }

    /// A drawing the page uses: its SHA-256, which names it.
    fn drawn(&mut self, svg: String) -> String {
        use sha2::Digest as _;
        let bytes = svg.into_bytes();
        let hash: String = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if !self.drawings.iter().any(|(known, _)| *known == hash) {
            let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
            self.drawings.push((hash.clone(), data));
        }
        hash
    }

    /// The resources the page uses, in the document's order, each once,
    /// then the drawings the projection made.
    fn resources(&self) -> Vec<v5::Resource> {
        let mut written = BTreeSet::new();
        let mut resources: Vec<v5::Resource> = self
            .document
            .resources
            .iter()
            .filter(|resource| {
                let hash = resource.sha256.as_str();
                self.used.contains(hash) && written.insert(hash)
            })
            .map(|resource| v5::Resource {
                id: resource.sha256.to_string(),
                media_type: resource.media_type.to_string(),
                sha256: resource.sha256.to_string(),
                data_base64: resource.data_base64.clone().unwrap_or_default(),
                stored: None,
            })
            .collect();
        for (hash, data) in &self.drawings {
            if written.insert(hash) {
                resources.push(v5::Resource {
                    id: hash.clone(),
                    media_type: "image/svg+xml".to_owned(),
                    sha256: hash.clone(),
                    data_base64: data.clone(),
                    stored: None,
                });
            }
        }
        resources
    }

    /// The data fields with their labels, then the derived columns.
    fn fields(&self) -> Vec<v5::Field> {
        let Some(data) = &self.document.data else {
            return Vec::new();
        };
        data.fields
            .iter()
            .map(|field| v5::Field {
                key: field.key.to_string(),
                label: field
                    .label
                    .as_ref()
                    .map_or_else(|| field.key.to_string(), ToString::to_string),
            })
            .chain(data.derived.iter().map(|derived| v5::Field {
                key: derived.name.to_string(),
                label: derived.name.to_string(),
            }))
            .collect()
    }
}

/// The v5 fields of a rectangle, ellipse or triangle.
struct NativeShape {
    fill: bool,
    fill_color: Option<String>,
    stroke_width: i64,
    stroke_color: Option<String>,
}

/// One axis of a crop in source pixels: its edges, `start` and
/// `start + size` in permille of `pixels`, each at the nearest whole pixel,
/// halves rounded up; at least one pixel, inside the image.
fn crop_axis(start: i64, size: NonZeroU64, pixels: u32) -> (i64, i64) {
    let pixels = i64::from(pixels.max(1));
    let start = start.clamp(0, 1000);
    let end = start
        .saturating_add(i64::try_from(size.get()).unwrap_or(1000))
        .min(1000);
    let from = ((start * pixels + 500) / 1000).min(pixels - 1);
    let to = ((end * pixels + 500) / 1000).min(pixels);
    (from, (to - from).max(1))
}

/// An image's width and height from its header, as the `image` crate reads
/// it before decoding: the size v5 decodes the image at.
pub(crate) fn header_size(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// [`header_size`] of base64 bytes, decoding only as much as the header
/// needs: 4 KiB of the text, then 64 KiB, then 1 MiB, then all of it.
pub(crate) fn base64_header_size(data: &str) -> Option<(u32, u32)> {
    let text = data.as_bytes();
    let mut length = 4096usize;
    loop {
        let end = if length >= text.len() {
            text.len()
        } else {
            length - length % 4
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&text[..end])
            .ok()?;
        if let Some(size) = header_size(&bytes) {
            return Some(size);
        }
        if end == text.len() {
            return None;
        }
        length = length.saturating_mul(16);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(value: u64) -> NonZeroU64 {
        NonZeroU64::new(value).unwrap()
    }

    #[test]
    fn a_crop_axis_rounds_each_edge_to_the_nearest_pixel() {
        // The quarter of image-crop-small: 40 by 30 pixels.
        assert_eq!(crop_axis(250, size(500), 40), (10, 20));
        assert_eq!(crop_axis(250, size(500), 30), (8, 15));
        // An image 1000 pixels across reads permille as pixels.
        assert_eq!(crop_axis(200, size(500), 1000), (200, 500));
        // Wider, the same crop shows more pixels.
        assert_eq!(crop_axis(200, size(500), 1200), (240, 600));
        assert_eq!(crop_axis(0, size(1000), 1200), (0, 1200));
    }

    #[test]
    fn a_crop_axis_keeps_at_least_one_pixel_of_the_image() {
        assert_eq!(crop_axis(1000, size(1000), 40), (39, 1));
        assert_eq!(crop_axis(0, size(1), 40), (0, 1));
        assert_eq!(crop_axis(-5, size(2000), 4), (0, 4));
        assert_eq!(crop_axis(500, size(1), 1), (0, 1));
    }

    /// A 3 by 2 PNG whose 20,000-byte text chunk comes before its image
    /// data, so that its header is longer than the first prefix read.
    fn png_with_long_header() -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 3, 2);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .add_text_chunk("Comment".into(), "x".repeat(20_000))
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[0; 6]).unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn the_header_gives_the_size() {
        let png = png_with_long_header();
        assert_eq!(header_size(&png), Some((3, 2)));
        // The header runs past the first 4 KiB of base64.
        assert_eq!(header_size(&png[..3072]), None);
        let text = base64::engine::general_purpose::STANDARD.encode(&png);
        assert_eq!(base64_header_size(&text), Some((3, 2)));
        assert_eq!(base64_header_size(&text[..4096]), None);
        assert_eq!(base64_header_size("not base64!"), None);
        assert_eq!(base64_header_size("\u{e9}\u{e9}"), None);
        assert_eq!(base64_header_size(""), None);
    }
}
