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
    Text(krilla::text::Font),
    /// As the outlines of its glyphs: a face whose licence does not let a
    /// PDF embed it ([`FontEmbedding::embeds_in_pdf`]), or that krilla
    /// cannot read as a font.
    Outlines(GlyphOutlines),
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
                Item::GlyphRun(run) => self.read_face(&run.font, sources)?,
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

    /// Reads the face of the resource `hash`: from the text engine that laid
    /// the scene out, else from the document's resource. A face whose
    /// licence lets a PDF embed it is drawn as text; one whose licence does
    /// not is drawn as outlines, and each family of the document's fonts
    /// that names it gets a notice; one that krilla cannot read is drawn as
    /// outlines too, without a notice, since its licence is not the cause.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    fn read_face(&mut self, hash: &str, sources: &PdfSources<'_>) -> Result<(), PdfErrorCode> {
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
        let face = if FontEmbedding::of(&sfnt).embeds_in_pdf() {
            match krilla::text::Font::new(Data::from(sfnt), 0) {
                Some(font) => Face::Text(font),
                None => Face::Outlines(outlines),
            }
        } else {
            for family in families(hash, sources) {
                let notice = PdfNotice::FontOutlined { font: family };
                if !self.notices.contains(&notice) {
                    self.notices.push(notice);
                }
            }
            Face::Outlines(outlines)
        };
        self.faces.insert(hash.to_owned(), face);
        Ok(())
    }

    /// A build without the text layout cannot draw a glyph run.
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    #[allow(clippy::unused_self)]
    fn read_face(&mut self, _hash: &str, _sources: &PdfSources<'_>) -> Result<(), PdfErrorCode> {
        Err(PdfErrorCode::Resource)
    }
}

/// The families of the document's fonts whose source is the resource
/// `hash`, each once, in the document's order; else, for a face no font
/// names, the resource's name, where it has one.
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
    if families.is_empty() {
        let name = sources
            .document
            .resources
            .iter()
            .find(|resource| resource.sha256.as_str() == hash)
            .and_then(|resource| resource.name.as_ref())
            .map(|name| name.to_string())
            .filter(|name| !name.is_empty());
        families.extend(name);
    }
    families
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
