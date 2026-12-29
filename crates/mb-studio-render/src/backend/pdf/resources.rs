// SPDX-License-Identifier: AGPL-3.0-or-later
//! The images and faces a PDF's pages draw, each read once per resource hash
//! for the whole document, before the page that first draws it is begun.

use std::collections::HashMap;

use base64::Engine as _;
use krilla::Data;
use krilla::image::Image as PdfImage;

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::scene::GlyphOutlines;
use crate::scene::{Item, PageScene, resource_bytes};

use super::{PdfErrorCode, PdfSources};

/// What the document's pages have read so far.
#[derive(Default)]
pub(super) struct Resources {
    /// Each image, by the SHA-256 of its bytes: krilla writes one image
    /// object for each, however many times it is drawn.
    images: HashMap<String, PdfImage>,
    /// Each glyph run's face, by the SHA-256 of its resource.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    faces: HashMap<String, GlyphOutlines>,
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

    /// The outlines of the face of the resource `hash`, once read.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    pub(super) fn face(&self, hash: &str) -> Option<&GlyphOutlines> {
        self.faces.get(hash)
    }

    /// Reads the face of the resource `hash`: from the text engine that laid
    /// the scene out, else from the document's resource.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    fn read_face(&mut self, hash: &str, sources: &PdfSources<'_>) -> Result<(), PdfErrorCode> {
        if self.faces.contains_key(hash) {
            return Ok(());
        }
        let outlines = match sources.text.and_then(|engine| engine.face_data(hash)) {
            Some(sfnt) => GlyphOutlines::new(sfnt),
            None => {
                let resource = sources
                    .document
                    .resources
                    .iter()
                    .find(|resource| resource.sha256.as_str() == hash)
                    .ok_or(PdfErrorCode::ResourceMissing)?;
                let bytes = resource_bytes(resource, sources.store).map_err(missing_or_unread)?;
                crate::layout::face_sfnt(bytes.into_owned())
                    .and_then(|sfnt| GlyphOutlines::new(&sfnt))
            }
        };
        let outlines = outlines.ok_or(PdfErrorCode::Resource)?;
        self.faces.insert(hash.to_owned(), outlines);
        Ok(())
    }

    /// A build without the text layout cannot draw a glyph run.
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    #[allow(clippy::unused_self)]
    fn read_face(&mut self, _hash: &str, _sources: &PdfSources<'_>) -> Result<(), PdfErrorCode> {
        Err(PdfErrorCode::Resource)
    }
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
