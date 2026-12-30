// SPDX-License-Identifier: AGPL-3.0-or-later
//! PDF pages from page scenes, with krilla (story E4-23).
//!
//! [`PdfWriter`] writes one PDF page for each [`PageScene`] it is given, in
//! the order given, and [`write_pdf`] writes a list of scenes at once. Each
//! page is drawn in vectors, at its physical size: what the scene holds,
//! nothing more, so the PDF shows the page the other backends show.
//!
//! # How a scene becomes a page
//!
//! - **Size and boxes.** The page is the scene's bleed box
//!   ([`PageScene::bleed_box`]) in points, 72 to the inch: its media box and
//!   its bleed box. Its trim box is the page itself, inside the bleed on
//!   every side; a round trim is still trimmed to its square box. The
//!   scene's micrometres are drawn through one transform, so every length
//!   and coordinate keeps the scene's value, as a 32-bit float, which holds
//!   a coordinate of a metre within a tenth of a micrometre.
//! - **Background.** The scene's background paint fills the bleed box,
//!   under every item.
//! - **Opacity.** Each item at the top of the scene, an element's group, is
//!   the compositing unit (decision 9 of the E4 stories, after story
//!   E4-04's review): drawn as one, opaque, and composited once at its
//!   alpha, the alpha its items carry, as one transparency group with that
//!   constant alpha. So the fill and the outline of a translucent shape, or
//!   two of its glyphs, do not darken where they cross, as on the canvas and
//!   in v5. An opaque element is drawn without a group, and one at alpha 0
//!   not at all. A v6 group is never composited: its opacity is already in
//!   its elements' alpha. A placed SVG's own group opacity
//!   ([`Group::opacity`](crate::scene::Group::opacity), story E4-07) is a
//!   transparency group at that opacity inside its element's, as SVG
//!   composites it.
//! - **Groups.** A group's transform, an element's rotation or the matrix
//!   of an image a placed SVG embeds, then its clip, in its items'
//!   coordinates, then its items. A rotation is drawn with the scene's
//!   sines and cosines, exact at each quarter turn. A rectangle or a path
//!   clip is a clip path; an intersection, its clips one inside the other;
//!   a union of more than one clip, a soft mask filled where any of them
//!   keeps; a clip that keeps nothing, a union of none, leaves its group
//!   out.
//! - **Shapes** ([`Shape::outline`](crate::scene::Shape::outline)): the
//!   outline is one path, filled with the shape's fill rule, then stroked
//!   with its width, caps, joins, miter limit and dashes. A dash pattern
//!   that adds up to no length is drawn solid, as SVG draws it. A colour's
//!   alpha is the opacity of its fill or its outline.
//! - **Paints.** A linear gradient is an axial shading, a radial gradient a
//!   radial one from its focus to its outer circle; between two stops the
//!   colours and the alphas are mixed apart, with straight alpha, as SVG
//!   and the scene mix them (story E4-06). A linear gradient that repeats
//!   or reflects is drawn with krilla's PostScript functions; a radial one
//!   with its stops laid out again as often as the area it paints needs,
//!   at most 64 times: past its 64th period it pads with its last stop. A
//!   gradient without stops draws nothing, one with a single stop is that
//!   stop's colour, and one whose ends coincide or whose ellipse is flat is
//!   its last stop's colour, as SVG paints it. A pattern fills its
//!   background colour, then a tiling pattern of its tile, the marks in its
//!   foreground colour, each tile clipped to itself. In a translucent
//!   element MuPDF applies the element's alpha to a tiling pattern twice,
//!   once in the pattern and once more at the group (black over white at
//!   alpha 0.5 gives 193, not 127.5); poppler, Ghostscript and pdf.js paint
//!   it once, as ISO 32000-1 11.6.6 asks. krilla writes no `/ca 1` to set
//!   it back inside the group, as an opacity of 1 pushes nothing.
//! - **Images** are embedded once per resource hash in the document, the
//!   scene's [`embedded`](PageScene::embedded) images too, however many
//!   pages and placements draw them: a JPEG as its own bytes, which krilla
//!   passes through (DCT), a PNG decoded and compressed again without loss
//!   (Flate), with its alpha as a soft mask. The whole image is drawn where
//!   the scene's crop places it, and clipped to the crop's target within
//!   the element's box. No image is interpolated.
//! - **Bitmap text** ([`BitmapText`](crate::scene::BitmapText)): the dots
//!   its [`rectangles`](crate::scene::BitmapText::rectangles) light, on the
//!   grid of the dpi its [`dot`](crate::scene::BitmapText::dot) was laid
//!   out at, as one path filled in its colour: their outline, by bands of
//!   rows, drawn 1/128 of a dot inside. So poppler, rendering the page at
//!   that dpi without anti-aliasing, lights the dots the text lights, as
//!   the thermal print does (decision 19 of the E4 stories); a renderer
//!   that fills every pixel a path touches lights a pixel more otherwise.
//!   The inset is chosen for poppler, decision 19's renderer: MuPDF's
//!   rasteriser without anti-aliasing, at the dpi, loses dots with it. The
//!   dots carry no text: a reader cannot select, search or copy text in the
//!   built-in bitmap face, a barcode's human-readable line included, until
//!   story E4-52 lays invisible text over them (decision 24 of the E4
//!   stories).
//! - **Glyph runs** are text in their fonts (story E4-24): each run's glyphs
//!   are shown in its face, at its size, filled in its colour, each glyph
//!   where the scene places it, with the `ToUnicode` of the run's clusters,
//!   so that a reader can select, search and copy the run's text. The text
//!   of the PDF is so the text of the document's stories in outline faces,
//!   in the order the pages draw it; text in the built-in bitmap face is
//!   dots (above). A glyph's text runs from its cluster to the next greater
//!   cluster of the run, else to the end of the run's text
//!   ([`Glyph::cluster`](crate::scene::Glyph::cluster)), less what it ends
//!   with that draws nothing: white space and control characters, such as a
//!   tab, whose text the scene gives the glyph before it, and soft hyphens
//!   where no line breaks. A soft hyphen where a line breaks carries
//!   U+00AD, or "-" where it draws the face's glyph for U+002D, which the
//!   text's own hyphens draw too. krilla maps each glyph, in its font's
//!   `ToUnicode` map, to the first text the document shows it with, and
//!   writes the glyph shown later with other text as `/ActualText`, as it
//!   writes glyphs of one cluster, such as a letter and its accent, which
//!   carry its text once. A `.notdef` glyph, which stands for a character
//!   the face lacks, carries no text the first time it is shown, nor later
//!   with the same text: krilla writes no `ToUnicode` entry for glyph 0.
//!   Each face is embedded once for the whole document, as a subset of the
//!   glyphs the document draws (a CID font, `Identity-H`, with its
//!   `ToUnicode` map), however many runs and pages draw it, from the face
//!   the layout read. The glyphs of a run that turn alike and lie on one
//!   baseline are one text object, each placed by its offset from the
//!   object's origin, the glyph furthest back; its last glyph moves the pen
//!   past the glyph furthest along by the farthest the face's glyphs reach
//!   (the `head` table's box), as krilla takes the box of the object, to
//!   which a translucent element's transparency group and a soft mask clip
//!   it, from the pen. A run set italic in a face without an italic style
//!   ([`GlyphRun::slant`](crate::scene::GlyphRun::slant)) is skewed about
//!   its baseline, each point moved right by its height times the slant: a
//!   skew in the transform its text object is drawn in, which turns its
//!   text matrix as a skewed text matrix would. Text set along a path is
//!   drawn as positioned glyphs, each character's glyphs in a text object
//!   of their own, turned to the character's tangent
//!   ([`Glyph::rotation`](crate::scene::Glyph::rotation)), where the path
//!   turns. A run's underline is the scene's own rectangle or path before
//!   it, drawn as a shape.
//! - **Fonts drawn as outlines** (story E4-24, X5): a face whose licence
//!   does not let a PDF embed it, its OS/2 `fsType` the restricted licence
//!   or setting bit 8 (no subsetting) or bit 9 (bitmap embedding only)
//!   ([`FontEmbedding::embeds_in_pdf`](crate::font_embedding::FontEmbedding::embeds_in_pdf)),
//!   is drawn as the outlines of its glyphs
//!   ([`GlyphOutlines`](crate::scene::GlyphOutlines)), the curves every
//!   backend draws, filled in the run's colour, and the PDF holds no font
//!   of it. So is a face krilla cannot read or draw as the layout reads it,
//!   such as one with some malformed `head`, `name` or `fvar` tables or
//!   malformed colour bitmap strike sizes, or cannot subset: krilla subsets
//!   a face only when it writes the whole document, so a face is tried,
//!   before the page that first draws it is drawn, in a PDF of the glyphs
//!   that page draws in it, written and dropped, and a face that page draws
//!   a glyph past the face's glyphs in, which a malformed `cmap` can give,
//!   is not tried. A glyph only a later page draws is not tried: should
//!   krilla refuse the face with it, [`write_pdf`] writes the document
//!   again with the face as outlines, and [`PdfWriter::finish`] returns
//!   [`PdfErrorCode::Write`]; one past the face's glyphs is shown as glyph
//!   0, `.notdef`. Some malformed CFF and CFF2 tables still stop krilla's
//!   subsetter as it writes the document, and colour bitmap tables
//!   malformed otherwise may stop krilla (story E4-28). Each family of the
//!   document's fonts whose face is drawn as outlines is reported once, in
//!   the order the pages first draw it, as [`PdfNotice::FontOutlined`]
//!   where its licence forbids embedding it and as
//!   [`PdfNotice::FontUnembeddable`] otherwise, which [`PdfWriter::finish`]
//!   returns beside the bytes. Outlines carry no text. A build without the
//!   `text-layout` feature draws no glyph run.
//! - **Spot colours** are drawn in their colour, their swatch's, as process
//!   colours, until story E4-26 keeps them on their own plates.
//!
//! # Determinism
//!
//! The same scenes and options give the same bytes: no creation date is
//! written unless [`PdfOptions::created`] gives one, and the document's id
//! is a hash of its content, as krilla writes it without one of its own.
//! `/ViewerPreferences` is not written: story E6a-01 decides whether a PDF
//! asks viewers to print at its own size (`/PrintScaling /None`).
//!
//! The crate archive leaves this module out, with every file that needs a
//! fork (`Cargo.toml`, `exclude`).

mod draw;
mod paint;
mod resources;

use std::collections::HashSet;
use std::fmt;
use std::num::NonZeroU64;

use krilla::geom::{Rect as PdfRect, Size};
use krilla::metadata::{DateTime, Metadata};
use krilla::page::PageSettings;
use krilla::{Document, SerializeSettings};

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::layout::TextEngine;
use crate::model::StudioDocument;
use crate::scene::PageScene;
use crate::store::ResourceStore;

use resources::Resources;

/// Points, the PDF's unit of 1/72 inch, in a micrometre.
const POINTS_PER_MICROMETRE: f64 = 72.0 / 25_400.0;

/// A length in micrometres in points.
#[allow(clippy::cast_possible_truncation)]
fn points(micrometres: f64) -> f32 {
    (micrometres * POINTS_PER_MICROMETRE) as f32
}

/// When a PDF was made, in UTC: its creation date, which a request gives
/// (story E4-28), never the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PdfDate {
    /// The year, at most 9999.
    pub year: u16,
    /// The month, 1 to 12.
    pub month: u8,
    /// The day of the month, 1 to 31.
    pub day: u8,
    /// The hour, 0 to 23.
    pub hour: u8,
    /// The minute, 0 to 59.
    pub minute: u8,
    /// The second, 0 to 59.
    pub second: u8,
}

/// How [`PdfWriter`] writes a PDF.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct PdfOptions {
    /// The creation date written in the document's information and its XMP
    /// metadata. `None`, the default: none, so that the same pages give the
    /// same bytes.
    pub created: Option<PdfDate>,
}

/// Where a page's resources come from: the document its scene was built
/// from, the resource store the scene read, and the text engine that laid
/// its text out (`SceneOptions::text`, story E4-12).
#[derive(Debug, Clone, Copy)]
pub struct PdfSources<'a> {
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
}

impl<'a> PdfSources<'a> {
    /// The resources of `document` alone, without a store or a text engine.
    #[must_use]
    pub fn new(document: &'a StudioDocument) -> Self {
        Self {
            document,
            store: None,
            #[cfg(all(feature = "text-layout", mb_studio_forks))]
            text: None,
        }
    }
}

/// Why a PDF could not be written. Internal: the engine maps these codes to
/// its own when it exports (story E4-28).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PdfErrorCode {
    /// A page's size, its bleed included, is not a size a page can have:
    /// not above 0, or past what a 32-bit float holds in points.
    PageSize,
    /// [`PdfWriter::finish`] was called before any page was added.
    NoPages,
    /// The bytes of an image, or of a glyph run's face, are neither in the
    /// document's `dataBase64`, nor in the resource store, nor, for a face,
    /// in the text engine.
    ResourceMissing,
    /// An image cannot be read as its media type, PNG or JPEG, or a glyph
    /// run's face cannot be read, or this build, without the `text-layout`
    /// feature, cannot draw a glyph run.
    Resource,
    /// krilla could not write the document.
    Write,
}

impl PdfErrorCode {
    /// The code, such as `pdf.resource`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PageSize => "pdf.page_size",
            Self::NoPages => "pdf.no_pages",
            Self::ResourceMissing => "pdf.resource_missing",
            Self::Resource => "pdf.resource",
            Self::Write => "pdf.write",
        }
    }

    /// A fixed English sentence for the code, which never holds document
    /// data.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::PageSize => "A page is not a size a PDF page can have.",
            Self::NoPages => "The PDF has no page.",
            Self::ResourceMissing => "An image's or a font's bytes are not available.",
            Self::Resource => "An image or a font cannot be read.",
            Self::Write => "The PDF could not be written.",
        }
    }
}

impl fmt::Display for PdfErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a PDF could not be written: a code and, where it is known, the index
/// of the page, in the order the pages were added. Never document data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PdfError {
    /// What is wrong.
    pub code: PdfErrorCode,
    /// The index of the page the error is on.
    pub page: Option<usize>,
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.code.message())?;
        match self.page {
            Some(page) => write!(f, " (page {page})"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for PdfError {}

/// What a PDF could not keep as its scenes ask, which
/// [`PdfWriter::finish`] returns beside the bytes (story E4-24). The engine
/// returns each as a notice of its export (story E4-28); the enum is not
/// `#[non_exhaustive]`, so that a new kind fails to compile where the engine
/// maps them until it has a code.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PdfNotice {
    /// Text in the font family `font` is drawn as outlines, because the
    /// font's licence does not let a PDF embed it
    /// ([`FontEmbedding::embeds_in_pdf`](crate::font_embedding::FontEmbedding::embeds_in_pdf)):
    /// `font` is the family of the document's font whose face it is, each
    /// family once.
    FontOutlined {
        /// The font's family, as the document's font gives it.
        font: String,
    },
    /// Text in the font family `font` is drawn as outlines, because the PDF
    /// cannot embed the font, though its licence lets it: krilla cannot
    /// read its face as the layout does, or cannot subset it, such as a
    /// face with malformed tables. `font` is as for
    /// [`FontOutlined`](Self::FontOutlined).
    FontUnembeddable {
        /// The font's family, as the document's font gives it.
        font: String,
    },
}

impl PdfNotice {
    /// The notice's code, as the engine's export returns it:
    /// `export.font_outlined` or `export.font_unembeddable`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::FontOutlined { .. } => "export.font_outlined",
            Self::FontUnembeddable { .. } => "export.font_unembeddable",
        }
    }
}

/// A written PDF: its bytes and what it could not keep as its scenes ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfFile {
    /// The PDF's bytes.
    pub bytes: Vec<u8>,
    /// What the PDF could not keep, each once, in the order the pages first
    /// met it: each family whose text is drawn as outlines.
    pub notices: Vec<PdfNotice>,
}

/// A PDF written a page at a time: each page's scene can be dropped once it
/// is added, while each image and each face is kept, once, until
/// [`finish`](Self::finish) writes the document (story E4-28 exports a PDF
/// of any length so).
pub struct PdfWriter {
    pdf: Document,
    resources: Resources,
    pages: usize,
}

impl fmt::Debug for PdfWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PdfWriter")
            .field("pages", &self.pages)
            .finish_non_exhaustive()
    }
}

impl PdfWriter {
    /// A PDF without pages.
    #[must_use]
    pub fn new(options: &PdfOptions) -> Self {
        let mut pdf = Document::new_with(SerializeSettings::default());
        if let Some(date) = options.created {
            let created = DateTime::new(date.year)
                .month(date.month)
                .day(date.day)
                .hour(date.hour)
                .minute(date.minute)
                .second(date.second)
                .utc_offset_hour(0)
                .utc_offset_minute(0);
            pdf.set_metadata(Metadata::new().creation_date(created));
        }
        Self {
            pdf,
            resources: Resources::default(),
            pages: 0,
        }
    }

    /// How many pages have been added.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// Adds the page of `scene`, whose resources come from `sources`.
    ///
    /// # Errors
    ///
    /// A [`PdfError`] on this page when its size is not a page's
    /// ([`PdfErrorCode::PageSize`]), or the bytes of an image or a face it
    /// draws are not available ([`PdfErrorCode::ResourceMissing`]) or cannot
    /// be read ([`PdfErrorCode::Resource`]); the page is then not added, and
    /// the writer takes the next one. A PNG whose pixels do not decode is
    /// only found when the document is written ([`finish`](Self::finish)).
    pub fn add_page(
        &mut self,
        scene: &PageScene,
        sources: &PdfSources<'_>,
    ) -> Result<(), PdfError> {
        let page = self.pages;
        let refuse = |code| PdfError {
            code,
            page: Some(page),
        };
        let bleed = scene.bleed_box();
        let (width, height) = (points(bleed.width), points(bleed.height));
        let size = Size::from_wh(width, height).ok_or(refuse(PdfErrorCode::PageSize))?;
        let media = PdfRect::from_xywh(0.0, 0.0, width, height);
        let trim = PdfRect::from_xywh(
            points(scene.bleed),
            points(scene.bleed),
            points(scene.size.width),
            points(scene.size.height),
        );
        let (Some(media), Some(trim)) = (media, trim) else {
            return Err(refuse(PdfErrorCode::PageSize));
        };
        // Every resource the page draws is read before the page is begun,
        // so a page that cannot be drawn leaves nothing behind.
        self.resources.read(scene, sources).map_err(refuse)?;
        let settings = PageSettings::new(size)
            .with_bleed_box(Some(media))
            .with_trim_box(Some(trim));
        let mut pdf_page = self.pdf.start_page_with(settings);
        let mut surface = pdf_page.surface();
        // The page an image's error at `finish` is on: one more than its
        // index, as krilla's locations are not 0.
        if let Some(location) = u64::try_from(page)
            .ok()
            .and_then(|page| NonZeroU64::new(page.wrapping_add(1)))
        {
            surface.set_location(location);
        }
        draw::page(&mut surface, scene, &self.resources);
        surface.finish();
        pdf_page.finish();
        self.pages += 1;
        Ok(())
    }

    /// The PDF's bytes, with its notices: each family whose text the pages
    /// draw as outlines ([`PdfNotice`]).
    ///
    /// # Errors
    ///
    /// A [`PdfError`] without a page when no page was added
    /// ([`PdfErrorCode::NoPages`]); one with the page that first drew it
    /// when an image's pixels do not decode ([`PdfErrorCode::Resource`]);
    /// [`PdfErrorCode::Write`] when krilla refuses the document otherwise,
    /// such as a face it cannot subset with a glyph that only a page after
    /// the first to draw the face draws, which [`write_pdf`] writes again
    /// as outlines.
    pub fn finish(self) -> Result<PdfFile, PdfError> {
        self.write().map_err(|(error, _)| error)
    }

    /// [`finish`](Self::finish), and with its error the SHA-256 of the
    /// resource of each face drawn as text in the font krilla refused, if
    /// it refused one.
    fn write(self) -> Result<PdfFile, (PdfError, Vec<String>)> {
        if self.pages == 0 {
            return Err((
                PdfError {
                    code: PdfErrorCode::NoPages,
                    page: None,
                },
                Vec::new(),
            ));
        }
        let Self { pdf, resources, .. } = self;
        match pdf.finish() {
            Ok(bytes) => Ok(PdfFile {
                bytes,
                notices: resources.into_notices(),
            }),
            Err(krilla::error::KrillaError::Image(_, location, _)) => Err((
                PdfError {
                    code: PdfErrorCode::Resource,
                    page: location.and_then(|location| usize::try_from(location.get() - 1).ok()),
                },
                Vec::new(),
            )),
            Err(error) => {
                let faces = match &error {
                    krilla::error::KrillaError::Font(font, _) => resources.faces_of(font),
                    _ => Vec::new(),
                };
                Err((
                    PdfError {
                        code: PdfErrorCode::Write,
                        page: None,
                    },
                    faces,
                ))
            }
        }
    }
}

/// The PDF of `scenes`, a page each, in their order, every one's resources
/// from `sources`, with its notices. Should krilla refuse a face drawn as
/// text when it writes the document, such as one it cannot subset with a
/// glyph that only a page after the first to draw the face draws, the
/// document is written again with that face as outlines, and its notice.
///
/// # Errors
///
/// The first [`PdfError`] of [`PdfWriter::add_page`] or
/// [`PdfWriter::finish`].
pub fn write_pdf(
    scenes: &[PageScene],
    sources: &PdfSources<'_>,
    options: &PdfOptions,
) -> Result<PdfFile, PdfError> {
    let mut unembeddable = HashSet::new();
    loop {
        let mut writer = PdfWriter::new(options);
        writer.resources = Resources::drawing_as_outlines(unembeddable.clone());
        for scene in scenes {
            writer.add_page(scene, sources)?;
        }
        // Each face once: a face refused again is drawn as outlines.
        match writer.write() {
            Ok(file) => return Ok(file),
            Err((error, faces)) => {
                let refused = unembeddable.len();
                unembeddable.extend(faces);
                if unembeddable.len() == refused {
                    return Err(error);
                }
            }
        }
    }
}
