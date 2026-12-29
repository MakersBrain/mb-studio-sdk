// SPDX-License-Identifier: AGPL-3.0-or-later
//! The images and faces an SVG page draws, each read once per resource hash
//! before the page is written.

use std::collections::BTreeMap;
#[cfg(all(feature = "text-layout", mb_studio_forks))]
use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::scene::GlyphOutlines;
use crate::scene::{Item, PageScene, SceneErrorCode, resource_bytes};

use super::{SvgError, SvgErrorCode, SvgSources};

/// The first bytes of every PNG.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The first bytes of every JPEG: its start of image and the marker after
/// it.
const JPEG_SIGNATURE: &[u8] = b"\xff\xd8\xff";

/// An image the page draws: its bytes as the data URL every `<image>` of it
/// writes, and how many times the page draws it.
pub(super) struct ImageData {
    /// `data:image/png;base64,...` or `data:image/jpeg;base64,...`.
    pub(super) url: String,
    /// How many image items of the page draw it.
    pub(super) uses: usize,
}

/// What the page draws from its resources.
#[derive(Default)]
pub(super) struct Resources {
    /// Each image, by the SHA-256 of its bytes.
    pub(super) images: BTreeMap<String, ImageData>,
    /// Each glyph run's face, by the SHA-256 of its resource.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    faces: HashMap<String, GlyphOutlines>,
}

impl Resources {
    /// Reads every image and face `scene` draws.
    pub(super) fn read(scene: &PageScene, sources: &SvgSources<'_>) -> Result<Self, SvgError> {
        let mut resources = Self::default();
        let mut stack: Vec<(&Item, Option<usize>)> =
            scene.items.iter().rev().map(|item| (item, None)).collect();
        while let Some((item, element)) = stack.pop() {
            let refuse = |code| SvgError { code, element };
            match item {
                Item::Group(group) => {
                    let element = group.element.or(element);
                    stack.extend(group.items.iter().rev().map(|item| (item, element)));
                }
                Item::Image(image) => {
                    if let Some(read) = resources.images.get_mut(&image.resource) {
                        read.uses += 1;
                    } else {
                        let url = image_url(&image.resource, scene, sources).map_err(refuse)?;
                        resources
                            .images
                            .insert(image.resource.clone(), ImageData { url, uses: 1 });
                    }
                }
                Item::GlyphRun(run) => resources.read_face(&run.font, sources).map_err(refuse)?,
                Item::Shape(_) | Item::BitmapText(_) => {}
            }
        }
        Ok(resources)
    }

    /// The outlines of the face of the resource `hash`, once read.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    pub(super) fn face(&self, hash: &str) -> Option<&GlyphOutlines> {
        self.faces.get(hash)
    }

    /// Reads the face of the resource `hash`: from the text engine that laid
    /// the scene out, else from the document's resource.
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    fn read_face(&mut self, hash: &str, sources: &SvgSources<'_>) -> Result<(), SvgErrorCode> {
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
                    .ok_or(SvgErrorCode::ResourceMissing)?;
                let bytes = resource_bytes(resource, sources.store).map_err(missing_or_unread)?;
                crate::layout::face_sfnt(bytes.into_owned())
                    .and_then(|sfnt| GlyphOutlines::new(&sfnt))
            }
        };
        let outlines = outlines.ok_or(SvgErrorCode::Resource)?;
        self.faces.insert(hash.to_owned(), outlines);
        Ok(())
    }

    /// A build without the text layout cannot draw a glyph run.
    #[cfg(not(all(feature = "text-layout", mb_studio_forks)))]
    #[allow(clippy::unused_self)]
    fn read_face(&mut self, _hash: &str, _sources: &SvgSources<'_>) -> Result<(), SvgErrorCode> {
        Err(SvgErrorCode::Resource)
    }
}

/// The scene's error for a resource's bytes as the SVG's.
fn missing_or_unread(error: SceneErrorCode) -> SvgErrorCode {
    match error {
        SceneErrorCode::ResourceMissing => SvgErrorCode::ResourceMissing,
        _ => SvgErrorCode::Resource,
    }
}

/// The data URL of the image whose bytes have the SHA-256 `hash`: one the
/// scene's placed SVGs embed, else a resource of the document. Only a PNG
/// or a JPEG, whose bytes begin as their media type's do, is written, in
/// base64 encoded again from its bytes, so that a URL never holds anything
/// else, such as an SVG's markup, whatever the scene or the document says.
fn image_url(
    hash: &str,
    scene: &PageScene,
    sources: &SvgSources<'_>,
) -> Result<String, SvgErrorCode> {
    let (media_type, bytes) =
        if let Some(embedded) = scene.embedded.iter().find(|image| image.sha256 == hash) {
            let bytes = STANDARD
                .decode(&embedded.data_base64)
                .map_err(|_| SvgErrorCode::Resource)?;
            (embedded.media_type.as_str(), bytes)
        } else {
            let resource = sources
                .document
                .resources
                .iter()
                .find(|resource| resource.sha256.as_str() == hash)
                .ok_or(SvgErrorCode::ResourceMissing)?;
            let bytes = resource_bytes(resource, sources.store).map_err(missing_or_unread)?;
            (resource.media_type.as_str(), bytes.into_owned())
        };
    let media_type = match media_type {
        "image/png" if bytes.starts_with(PNG_SIGNATURE) => "image/png",
        "image/jpeg" if bytes.starts_with(JPEG_SIGNATURE) => "image/jpeg",
        _ => return Err(SvgErrorCode::Resource),
    };
    Ok(format!(
        "data:{media_type};base64,{}",
        STANDARD.encode(bytes)
    ))
}
