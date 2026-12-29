// SPDX-License-Identifier: AGPL-3.0-or-later
//! The images and faces a PDF's pages draw, each read once per resource hash
//! for the whole document, before the page that first draws it is begun.

use std::collections::HashMap;

use base64::Engine as _;
use krilla::Data;
use krilla::image::Image as PdfImage;

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::font_embedding::FontEmbedding;
#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::model::FontSource;
#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::scene::GlyphOutlines;
use crate::scene::{Item, PageScene, resource_bytes};

use super::{PdfErrorCode, PdfNotice, PdfSources};

/// How the glyph runs of one face are drawn (story E4-24).
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub(super) enum Face {
    /// As text in the face, which krilla subsets and embeds once for the
    /// whole document, however many runs and pages draw it, with the
    /// `ToUnicode` of the runs' clusters.
    Text(TextFace),
    /// As the outlines of its glyphs: a face whose licence does not let a
    /// PDF embed it ([`FontEmbedding::embeds_in_pdf`]), or that krilla
    /// cannot read or subset.
    Outlines(GlyphOutlines),
}

/// A face drawn as text, with what its text objects need besides krilla's
/// font.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
pub(super) struct TextFace {
    /// The face, as krilla embeds it.
    pub(super) font: krilla::text::Font,
    /// How far right of its origin any glyph of the face may reach, in ems
    /// ([`GlyphOutlines::right`]): a text object's box reaches that far
    /// past its last glyph.
    pub(super) right: f64,
    /// The face's glyph for U+002D HYPHEN-MINUS, which a soft hyphen at a
    /// break draws in a face without U+2010 (story E4-09).
    pub(super) hyphen: Option<u32>,
}

/// What the document's pages have read so far.
#[derive(Default)]
pub(super) struct Resources {
    /// Each image, by the SHA-256 of its bytes: krilla writes one image
    /// object for each, however many times it is drawn.
    images: HashMap<String, PdfImage>,
    /// Each glyph run's face, by the SHA-256 of its resource.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    faces: HashMap<String, Face>,
    /// What the document could not keep as asked, in the order the pages
    /// first met it: each family whose text is drawn as outlines, once.
    notices: Vec<PdfNotice>,
}

impl Resources {
    /// Reads every image and face `scene` draws that no page before it has.
    pub(super) fn read(
        &mut self,
        scene: &PageScene,
        sources: &PdfSources<'_>,
    ) -> Result<(), PdfErrorCode> {
        let mut stack: Vec<&Item> = scene.items.iter().rev().collect();
        while let Some(item) = stack.pop() {
            match item {
                Item::Group(group) => stack.extend(group.items.iter().rev()),
                Item::Image(image) => {
                    if !self.images.contains_key(&image.resource) {
                        let read = read_image(&image.resource, scene, sources)?;
                        self.images.insert(image.resource.clone(), read);
                    }
                }
                Item::GlyphRun(run) => self.read_face(&run.font, scene, sources)?,
                Item::Shape(_) | Item::BitmapText(_) => {}
            }
        }
        Ok(())
    }

    /// The image whose bytes have the SHA-256 `hash`, once read.
    pub(super) fn image(&self, hash: &str) -> Option<&PdfImage> {
        self.images.get(hash)
    }

    /// How the face of the resource `hash` is drawn, once read.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    pub(super) fn face(&self, hash: &str) -> Option<&Face> {
        self.faces.get(hash)
    }

    /// The notices, once the document is written.
    pub(super) fn into_notices(self) -> Vec<PdfNotice> {
        self.notices
    }

    /// Reads the face of the resource `hash`, which `scene` draws first:
    /// from the text engine that laid the scene out, else from the
    /// document's resource. A face whose licence lets a PDF embed it, that
    /// krilla reads, and whose subset of the glyphs `scene` draws in it
    /// krilla writes, is drawn as text. Any other is drawn as outlines, and
    /// each family of the document's fonts that names it gets a notice: one
    /// whose licence forbids embedding it, and one the PDF cannot embed,
    /// which a reader would see the same way.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    fn read_face(
        &mut self,
        hash: &str,
        scene: &PageScene,
        sources: &PdfSources<'_>,
    ) -> Result<(), PdfErrorCode> {
        if self.faces.contains_key(hash) {
            return Ok(());
        }
        let sfnt = match sources.text.and_then(|engine| engine.face_data(hash)) {
            Some(sfnt) => sfnt.to_vec(),
            None => {
                let resource = sources
                    .document
                    .resources
                    .iter()
                    .find(|resource| resource.sha256.as_str() == hash)
                    .ok_or(PdfErrorCode::ResourceMissing)?;
                let bytes = resource_bytes(resource, sources.store).map_err(missing_or_unread)?;
                crate::layout::face_sfnt(bytes.into_owned()).ok_or(PdfErrorCode::Resource)?
            }
        };
        let outlines = GlyphOutlines::new(&sfnt).ok_or(PdfErrorCode::Resource)?;
        let font = (FontEmbedding::of(&sfnt).embeds_in_pdf() && !breaks_krilla(&sfnt))
            .then(|| krilla::text::Font::new(Data::from(sfnt), 0))
            .flatten()
            .filter(|font| subsets(font, &glyphs_of(scene, hash)));
        let face = match font {
            Some(font) => Face::Text(TextFace {
                font,
                right: outlines.right(),
                hyphen: outlines.glyph_for('-'),
            }),
            None => {
                for family in families(hash, sources) {
                    let notice = PdfNotice::FontOutlined { font: family };
                    if !self.notices.contains(&notice) {
                        self.notices.push(notice);
                    }
                }
                Face::Outlines(outlines)
            }
        };
        self.faces.insert(hash.to_owned(), face);
        Ok(())
    }

    /// A build without the text layout cannot draw a glyph run.
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    #[allow(clippy::unused_self)]
    fn read_face(
        &mut self,
        _hash: &str,
        _scene: &PageScene,
        _sources: &PdfSources<'_>,
    ) -> Result<(), PdfErrorCode> {
        Err(PdfErrorCode::Resource)
    }
}

/// The families of the document's fonts whose source is the resource
/// `hash`, each once, in the document's order. Every face a glyph run of a
/// document draws is one of its fonts'.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn families(hash: &str, sources: &PdfSources<'_>) -> Vec<String> {
    let mut families: Vec<String> = Vec::new();
    for font in &sources.document.fonts {
        let FontSource::Resource(resource) = &font.source else {
            continue;
        };
        if resource.as_str() == hash && !families.iter().any(|family| **family == *font.family) {
            families.push(font.family.to_string());
        }
    }
    families
}

/// Whether krilla would panic reading `sfnt`: the read-fonts 0.39 under
/// krilla's skrifa unwraps the glyph count of a `post` table of version 2
/// too short to hold one, which read-fonts 0.47 reads as none. Such a face
/// is drawn as outlines, as one krilla cannot read.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn breaks_krilla(sfnt: &[u8]) -> bool {
    use read_fonts::TableProvider as _;
    read_fonts::FontRef::from_index(sfnt, 0)
        .and_then(|font| font.post())
        .is_ok_and(|post| {
            post.version() == read_fonts::types::Version16Dot16::VERSION_2_0
                && post.num_glyphs().is_none()
        })
}

/// The glyphs `scene` draws in the face of the resource `hash`, each once.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn glyphs_of(scene: &PageScene, hash: &str) -> Vec<u32> {
    let mut glyphs = std::collections::BTreeSet::new();
    let mut stack: Vec<&Item> = scene.items.iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group(group) => stack.extend(&group.items),
            Item::GlyphRun(run) if run.font == hash => {
                glyphs.extend(run.glyphs.iter().map(|glyph| glyph.id));
            }
            _ => {}
        }
    }
    glyphs.into_iter().collect()
}

/// A glyph of a probe's text.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
struct Probe(krilla::text::GlyphId);

#[cfg(all(feature = "text-layout", mb_studio_forks))]
impl krilla::text::Glyph for Probe {
    fn glyph_id(&self) -> krilla::text::GlyphId {
        self.0
    }

    fn text_range(&self) -> std::ops::Range<usize> {
        0..0
    }

    fn x_advance(&self, _size: f32) -> f32 {
        0.0
    }

    fn x_offset(&self, _size: f32) -> f32 {
        0.0
    }

    fn y_offset(&self, _size: f32) -> f32 {
        0.0
    }

    fn y_advance(&self, _size: f32) -> f32 {
        0.0
    }

    fn location(&self) -> Option<krilla::surface::Location> {
        None
    }
}

/// Whether krilla writes `font` as a subset of `glyphs`: a document of one
/// page that shows them, written and dropped. krilla subsets a face only
/// when it writes the whole document, where a face it cannot subset, such
/// as one without a `post` table, would refuse the export; a face is so
/// tried with the glyphs of the page that first draws it, before that page
/// is drawn. A glyph only a later page draws is not tried.
#[cfg(all(feature = "text-layout", mb_studio_forks))]
fn subsets(font: &krilla::text::Font, glyphs: &[u32]) -> bool {
    let Some(size) = krilla::geom::Size::from_wh(1.0, 1.0) else {
        return false;
    };
    let mut document = krilla::Document::new_with(krilla::SerializeSettings::default());
    let mut page = document.start_page_with(krilla::page::PageSettings::new(size));
    let mut surface = page.surface();
    let shown: Vec<Probe> = glyphs
        .iter()
        .map(|&glyph| Probe(krilla::text::GlyphId::new(glyph)))
        .collect();
    surface.draw_glyphs(
        krilla::geom::Point::from_xy(0.0, 0.0),
        &shown,
        font.clone(),
        "",
        1.0,
        false,
    );
    surface.finish();
    page.finish();
    document.finish().is_ok()
}

/// The scene's error for a resource's bytes as the PDF's.
fn missing_or_unread(error: crate::scene::SceneErrorCode) -> PdfErrorCode {
    match error {
        crate::scene::SceneErrorCode::ResourceMissing => PdfErrorCode::ResourceMissing,
        _ => PdfErrorCode::Resource,
    }
}

/// The image whose bytes have the SHA-256 `hash`: one the scene's placed
/// SVGs embed, else a resource of the document. A JPEG keeps its bytes,
/// which krilla writes as they are; a PNG is decoded, and its pixels are
/// compressed again when the document is written.
fn read_image(
    hash: &str,
    scene: &PageScene,
    sources: &PdfSources<'_>,
) -> Result<PdfImage, PdfErrorCode> {
    let (media_type, bytes) =
        if let Some(embedded) = scene.embedded.iter().find(|image| image.sha256 == hash) {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&embedded.data_base64)
                .map_err(|_| PdfErrorCode::Resource)?;
            (embedded.media_type.as_str(), bytes)
        } else {
            let resource = sources
                .document
                .resources
                .iter()
                .find(|resource| resource.sha256.as_str() == hash)
                .ok_or(PdfErrorCode::ResourceMissing)?;
            let bytes = resource_bytes(resource, sources.store).map_err(missing_or_unread)?;
            (resource.media_type.as_str(), bytes.into_owned())
        };
    let image = match media_type {
        "image/jpeg" => PdfImage::from_jpeg(Data::from(bytes), false),
        "image/png" => PdfImage::from_png(Data::from(bytes), false),
        _ => return Err(PdfErrorCode::Resource),
    };
    image.map_err(|_| PdfErrorCode::Resource)
}
