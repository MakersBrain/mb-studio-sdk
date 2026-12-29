// SPDX-License-Identifier: AGPL-3.0-or-later
//! The resources a page's scene reads (story E4-07): the size of each image
//! from its header and each placed SVG's tree, read once per resource hash
//! while the page is built, and what the placed SVGs embed or leave out.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use base64::Engine as _;

use crate::model::StudioDocument;
use crate::model::generated::{ElementFit, ImageCrop, Resource};
use crate::store::ResourceStore;

use super::error::SceneErrorCode;
use super::image::{check_pixels, scene_fit, source_milli, source_rect, target, wider_milli};
use super::svg::{self, ParsedSvg};
use super::types::{
    Clip, EmbeddedImage, Image, Item, LeftOut, PixelSize, RasterHint, Rect, SvgPart,
};

/// What one page's build has read of its resources, and what its placed
/// SVGs add to the scene.
pub(super) struct Media<'d> {
    document: &'d StudioDocument,
    store: Option<&'d ResourceStore>,
    /// The size of each image resource read so far, by hash.
    sizes: HashMap<&'d str, PixelSize>,
    /// The tree of each placed SVG read so far, by hash.
    svgs: HashMap<&'d str, Rc<ParsedSvg>>,
    /// The images the placed SVGs embed, each once.
    embedded: Vec<EmbeddedImage>,
    /// The hashes of `embedded`.
    embedded_hashes: HashSet<String>,
    /// Each embedded image's hash and its size, by the address
    /// of its bytes in a tree of `svgs`, which every placement of that SVG
    /// shares, so that its bytes are hashed once.
    embedded_at: HashMap<usize, (String, PixelSize)>,
    /// What the placed SVGs leave out, in the order met.
    left_out: Vec<LeftOut>,
    left_out_seen: HashSet<LeftOut>,
    /// The path commands the placed SVGs have drawn so far.
    pub(super) svg_commands: usize,
}

impl<'d> Media<'d> {
    pub(super) fn new(document: &'d StudioDocument, store: Option<&'d ResourceStore>) -> Self {
        Self {
            document,
            store,
            sizes: HashMap::new(),
            svgs: HashMap::new(),
            embedded: Vec::new(),
            embedded_hashes: HashSet::new(),
            embedded_at: HashMap::new(),
            left_out: Vec::new(),
            left_out_seen: HashSet::new(),
            svg_commands: 0,
        }
    }

    /// The images the placed SVGs embed and what they leave out, for the
    /// page's scene.
    pub(super) fn finish(self) -> (Vec<EmbeddedImage>, Vec<LeftOut>) {
        (self.embedded, self.left_out)
    }

    /// The document's resource with this hash.
    fn resource(&self, hash: &str) -> Result<&'d Resource, SceneErrorCode> {
        self.document
            .resources
            .iter()
            .find(|candidate| candidate.sha256.as_str() == hash)
            .ok_or(SceneErrorCode::Reference)
    }

    /// The item of a placed image: its source, the document's crop in its
    /// pixels exactly, drawn as its fit places it in `bounds`. None when the
    /// crop shows nothing of it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn image(
        &mut self,
        hash: &'d str,
        bounds: Rect,
        fit: ElementFit,
        crop: Option<&ImageCrop>,
        hint: Option<RasterHint>,
        alpha: u16,
    ) -> Result<Vec<Item>, SceneErrorCode> {
        let resource = self.resource(hash)?;
        let pixels = match self.sizes.get(hash) {
            Some(pixels) => *pixels,
            None => {
                check_image_type(resource.media_type.as_str())?;
                let pixels = self.header_size(resource)?;
                self.sizes.insert(hash, pixels);
                pixels
            }
        };
        let Some(milli) = source_milli(pixels, crop) else {
            return Ok(Vec::new());
        };
        let fit = scene_fit(fit);
        #[allow(clippy::cast_precision_loss)]
        let target = target(
            bounds,
            milli[2] as f64,
            milli[3] as f64,
            fit,
            wider_milli(bounds.width, bounds.height, milli),
        )
        .ok_or(SceneErrorCode::OutOfRange)?;
        Ok(vec![Item::Image(Image {
            bounds,
            resource: hash.to_owned(),
            pixels,
            source: source_rect(milli).ok_or(SceneErrorCode::OutOfRange)?,
            target,
            fit,
            hint,
            alpha,
        })])
    }

    /// An image's size from its header alone, as the projection reads it
    /// (`project.rs`, `image_size`): from the store when it holds the bytes,
    /// else from as much of the document's `dataBase64` as the header needs.
    fn header_size(&self, resource: &Resource) -> Result<PixelSize, SceneErrorCode> {
        let size = if let Some(stored) = self
            .store
            .and_then(|store| store.get(resource.sha256.as_str()))
        {
            crate::project::header_size(&stored.bytes)
        } else if let Some(data) = resource
            .data_base64
            .as_deref()
            .filter(|data| !data.is_empty())
        {
            crate::project::base64_header_size(data)
        } else {
            return Err(SceneErrorCode::ResourceMissing);
        };
        let (width, height) = size.ok_or(SceneErrorCode::Resource)?;
        check_pixels(width, height)
    }

    /// The items of a placed SVG in `bounds` and what they are clipped to:
    /// the SVG contained in the box, as the canvas and v5 place it.
    pub(super) fn svg(
        &mut self,
        hash: &'d str,
        element: usize,
        bounds: Rect,
        alpha: u16,
    ) -> Result<(Vec<Item>, Clip), SceneErrorCode> {
        let parsed = match self.svgs.get(hash) {
            Some(parsed) => Rc::clone(parsed),
            None => {
                let resource = self.resource(hash)?;
                if resource.media_type.as_str() != "image/svg+xml" {
                    return Err(SceneErrorCode::Resource);
                }
                let bytes = resource_bytes(resource, self.store)?;
                let parsed = Rc::new(svg::parse(&bytes)?);
                self.svgs.insert(hash, Rc::clone(&parsed));
                parsed
            }
        };
        svg::place(self, &parsed, element, bounds, alpha)
    }

    /// The hash and size of an image a placed SVG embeds, its bytes kept
    /// once for the scene.
    pub(super) fn embed(
        &mut self,
        bytes: &std::sync::Arc<Vec<u8>>,
        media_type: &str,
    ) -> Result<(String, PixelSize), SceneErrorCode> {
        let address = std::sync::Arc::as_ptr(bytes) as usize;
        if let Some(found) = self.embedded_at.get(&address) {
            return Ok(found.clone());
        }
        let (width, height) = crate::project::header_size(bytes).ok_or(SceneErrorCode::Resource)?;
        let pixels = check_pixels(width, height)?;
        let hash = crate::store::sha256_hex(bytes);
        if self.embedded_hashes.insert(hash.clone()) {
            self.embedded.push(EmbeddedImage {
                sha256: hash.clone(),
                media_type: media_type.to_owned(),
                data_base64: base64::engine::general_purpose::STANDARD.encode(bytes.as_slice()),
            });
        }
        self.embedded_at.insert(address, (hash.clone(), pixels));
        Ok((hash, pixels))
    }

    /// Notes that a placed SVG has a part the scene leaves out, once per
    /// element and part.
    pub(super) fn leave_out(&mut self, element: usize, part: SvgPart) {
        let entry = LeftOut { element, part };
        if self.left_out_seen.insert(entry) {
            self.left_out.push(entry);
        }
    }
}

/// [`SceneErrorCode::Resource`] for an image whose media type is not PNG or
/// JPEG, which the scene reads (story E5-11 adds WebP and GIF).
pub(super) fn check_image_type(media_type: &str) -> Result<(), SceneErrorCode> {
    match media_type {
        "image/png" | "image/jpeg" => Ok(()),
        _ => Err(SceneErrorCode::Resource),
    }
}

/// A resource's bytes: from the store when it holds them, else the
/// document's `dataBase64`, as the projection reads them. An empty
/// `dataBase64` leaves the bytes out, as an absent one does.
pub(crate) fn resource_bytes<'r>(
    resource: &'r Resource,
    store: Option<&'r ResourceStore>,
) -> Result<Cow<'r, [u8]>, SceneErrorCode> {
    if let Some(stored) = store.and_then(|store| store.get(resource.sha256.as_str())) {
        return Ok(Cow::Borrowed(&stored.bytes));
    }
    let data = resource
        .data_base64
        .as_deref()
        .filter(|data| !data.is_empty())
        .ok_or(SceneErrorCode::ResourceMissing)?;
    base64::engine::general_purpose::STANDARD
        .decode(data)
        .map(Cow::Owned)
        .map_err(|_| SceneErrorCode::Resource)
}
