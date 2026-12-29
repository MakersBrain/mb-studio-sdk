// SPDX-License-Identifier: AGPL-3.0-or-later
//! Images in the scene (story E4-07): where the crop and the fit place an
//! image, exactly, and the decoding of each image once per resource hash for
//! the backends that draw its pixels.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use base64::Engine as _;

use crate::model::StudioDocument;
use crate::model::generated::{ElementFit, ImageCrop};
use crate::store::ResourceStore;

use super::build::coordinate;
use super::error::SceneErrorCode;
use super::types::{Fit, PageScene, PixelSize, Rect};
use super::{MAX_IMAGE_PIXELS, media};

/// The part of an image of `pixels` that a crop shows, in thousandths of a
/// pixel, as integers: each edge at its permille of the image, inside it,
/// exactly. `None` when it shows nothing of the image, which only a crop
/// that starts at its right or bottom edge does.
pub(super) fn source_milli(pixels: PixelSize, crop: Option<&ImageCrop>) -> Option<[u64; 4]> {
    let Some(crop) = crop else {
        return Some([
            0,
            0,
            u64::from(pixels.width) * 1000,
            u64::from(pixels.height) * 1000,
        ]);
    };
    let (x, width) = crop_axis(crop.x.0, crop.width.get(), pixels.width)?;
    let (y, height) = crop_axis(crop.y.0, crop.height.get(), pixels.height)?;
    Some([x, y, width, height])
}

/// One axis of a crop: its start and its length in thousandths of a pixel,
/// its edges at `start` and `start + size` permille of `pixels`, clamped to
/// the image. A permille of a whole number of pixels is a whole number of
/// thousandths of a pixel, so nothing is rounded, where the projection
/// rounds each edge to a whole pixel (`project.rs`, `crop_axis`).
fn crop_axis(start: i64, size: u64, pixels: u32) -> Option<(u64, u64)> {
    let start = u64::try_from(start.clamp(0, 1000)).unwrap_or(0);
    let end = start.saturating_add(size).min(1000);
    (end > start).then(|| {
        let pixels = u64::from(pixels);
        (start * pixels, (end - start) * pixels)
    })
}

/// A source in thousandths of a pixel as the scene holds it, in pixels: each
/// value a whole number of thousandths, through [`coordinate`] as every
/// value of the scene, which its JSON form writes and reads back exactly.
#[allow(clippy::cast_precision_loss)]
pub(super) fn source_rect(milli: [u64; 4]) -> Option<Rect> {
    // A permille of at most 25,000,000 pixels: at most 2.5 * 10^10, which an
    // `f64` holds exactly, and divided by 1000 the nearest `f64` to the exact
    // decimal, which `coordinate` keeps.
    let [x, y, width, height] = milli.map(|value| coordinate(value as f64 / 1000.0));
    Some(Rect {
        x: x?,
        y: y?,
        width: width?,
        height: height?,
    })
}

/// The scene's fit of the document's.
pub(super) fn scene_fit(fit: ElementFit) -> Fit {
    match fit {
        ElementFit::Contain => Fit::Contain,
        ElementFit::Cover => Fit::Cover,
        ElementFit::Stretch => Fit::Stretch,
    }
}

/// Where a source `width` by `height` (in any unit, both above 0) is drawn
/// in `bounds` as `fit` places it, as the canvas's `object-fit` places an
/// image: the box itself for `stretch`; the largest rectangle of the
/// source's proportions inside the box for `contain`, and the smallest that
/// covers it for `cover`, centred. Its edges are whole nanometres (see
/// [`coordinate`]); `None` past [`MAX_COORDINATE`](super::MAX_COORDINATE).
///
/// `wider` says whether the box is wider than the source in proportion,
/// which the caller works out exactly where it can.
pub(super) fn target(
    bounds: Rect,
    width: f64,
    height: f64,
    fit: Fit,
    wider: Option<bool>,
) -> Option<Rect> {
    // Neither wider nor narrower: every fit is the box itself.
    let Some(wider) = wider else {
        return Some(bounds);
    };
    // A `contain` source in a wider box fills its height, a `cover` one its
    // width.
    let full_height = match fit {
        Fit::Stretch => return Some(bounds),
        Fit::Contain => wider,
        Fit::Cover => !wider,
    };
    let (drawn_width, drawn_height) = if full_height {
        (bounds.height * width / height, bounds.height)
    } else {
        (bounds.width, bounds.width * height / width)
    };
    Some(Rect {
        x: coordinate(bounds.x + (bounds.width - drawn_width) / 2.0)?,
        y: coordinate(bounds.y + (bounds.height - drawn_height) / 2.0)?,
        width: coordinate(drawn_width)?,
        height: coordinate(drawn_height)?,
    })
}

/// Whether a box `width` by `height` micrometres, both whole, is wider in
/// proportion than a source `milli` thousandths of a pixel across and down:
/// `Some(true)` or `Some(false)`, or `None` when they have the same
/// proportions. Worked out in integers, so exactly.
pub(super) fn wider_milli(width: f64, height: f64, milli: [u64; 4]) -> Option<bool> {
    // The box's sides are whole micrometres within 10^12, and the source's
    // at most 2.5 * 10^10: each product fits an i128 exactly.
    #[allow(clippy::cast_possible_truncation)]
    let (width, height) = (width as i128, height as i128);
    let across = width * i128::from(milli[3]);
    let down = height * i128::from(milli[2]);
    match across.cmp(&down) {
        std::cmp::Ordering::Greater => Some(true),
        std::cmp::Ordering::Less => Some(false),
        std::cmp::Ordering::Equal => None,
    }
}

/// An image decoded for drawing: 8-bit sRGB with straight alpha, four bytes
/// a pixel, rows top to bottom without padding, as the decoder gives it, the
/// colour profile and the EXIF orientation not applied (story E5-11 applies
/// the orientation).
///
/// For an 8-bit image, v5's grey of a pixel, `rec709_luma` over white
/// (`v5/resources.rs`), is the grey of these bytes, so the dots backend
/// (story E4-17) can draw v5's greys from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The pixels, red, green, blue and alpha.
    pub rgba: Vec<u8>,
}

/// Decodes a PNG or a JPEG, guessing which from its bytes as v5 does
/// (`v5/resources.rs`), into a [`DecodedImage`].
///
/// # Errors
///
/// [`SceneErrorCode::ImageTooLarge`] for an image of more than
/// [`MAX_IMAGE_PIXELS`] pixels, which its header gives before any pixel is
/// decoded, and [`SceneErrorCode::Resource`] for bytes that are not a PNG
/// or a JPEG that decodes.
pub fn decode_image(bytes: &[u8]) -> Result<DecodedImage, SceneErrorCode> {
    let reader = || {
        image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| SceneErrorCode::Resource)
    };
    let (width, height) = reader()?
        .into_dimensions()
        .map_err(|_| SceneErrorCode::Resource)?;
    check_pixels(width, height)?;
    let mut reader = reader()?;
    let mut limits = image::Limits::default();
    // As v5 bounds its decoder: no side over the pixel limit, and at most
    // eight bytes a pixel allocated.
    let side = u32::try_from(MAX_IMAGE_PIXELS).unwrap_or(u32::MAX);
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = MAX_IMAGE_PIXELS.checked_mul(8);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| match error {
        image::ImageError::Limits(_) => SceneErrorCode::ImageTooLarge,
        _ => SceneErrorCode::Resource,
    })?;
    let rgba = image.into_rgba8();
    Ok(DecodedImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// [`SceneErrorCode::ImageTooLarge`] past [`MAX_IMAGE_PIXELS`], and
/// [`SceneErrorCode::Resource`] for an image with no pixels.
pub(super) fn check_pixels(width: u32, height: u32) -> Result<PixelSize, SceneErrorCode> {
    if width == 0 || height == 0 {
        return Err(SceneErrorCode::Resource);
    }
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(SceneErrorCode::ImageTooLarge);
    }
    Ok(PixelSize { width, height })
}

/// The images that a scene draws, each decoded once per resource hash, for
/// the backends that draw their pixels (stories E4-17, E4-18 and E4-23).
///
/// It keeps every image it has decoded until it is dropped: story E4-19
/// bounds it in bytes.
#[derive(Debug, Default)]
pub struct ImageCache {
    images: HashMap<String, Arc<DecodedImage>>,
    decodes: u64,
}

impl ImageCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The decoded image whose bytes have the SHA-256 `resource`, as an
    /// [`Image`](super::Image) of `scene` names it: one of the scene's
    /// [`embedded`](PageScene::embedded) images, or a resource of `document`
    /// whose bytes are in `store` or in its `dataBase64`. Decoded the first
    /// time only.
    ///
    /// # Errors
    ///
    /// [`SceneErrorCode::Reference`] when neither the scene nor the document
    /// has the hash, [`SceneErrorCode::ResourceMissing`] when the document's
    /// resource has no bytes here, and the errors of [`decode_image`],
    /// [`SceneErrorCode::Resource`] also for a media type other than PNG and
    /// JPEG.
    pub fn image(
        &mut self,
        resource: &str,
        scene: &PageScene,
        document: &StudioDocument,
        store: Option<&ResourceStore>,
    ) -> Result<Arc<DecodedImage>, SceneErrorCode> {
        if let Some(image) = self.images.get(resource) {
            return Ok(Arc::clone(image));
        }
        let bytes = if let Some(embedded) = scene
            .embedded
            .iter()
            .find(|embedded| embedded.sha256 == resource)
        {
            media::check_image_type(&embedded.media_type)?;
            Cow::Owned(
                base64::engine::general_purpose::STANDARD
                    .decode(&embedded.data_base64)
                    .map_err(|_| SceneErrorCode::Resource)?,
            )
        } else {
            let found = document
                .resources
                .iter()
                .find(|candidate| candidate.sha256.as_str() == resource)
                .ok_or(SceneErrorCode::Reference)?;
            media::check_image_type(found.media_type.as_str())?;
            media::resource_bytes(found, store)?
        };
        let image = Arc::new(decode_image(&bytes)?);
        self.decodes += 1;
        self.images.insert(resource.to_owned(), Arc::clone(&image));
        Ok(image)
    }

    /// How many images the cache has decoded.
    #[must_use]
    pub fn decodes(&self) -> u64 {
        self.decodes
    }

    /// How many decoded images it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.images.len()
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{Fit, PixelSize, Rect, crop_axis, source_milli, source_rect, target, wider_milli};

    #[test]
    fn a_crop_axis_is_exact_in_thousandths_of_a_pixel() {
        // The quarter of image-crop-small, 40 by 30 pixels: 7.5 pixels down,
        // where the projection's `crop_axis` rounds to 8.
        assert_eq!(crop_axis(250, 500, 40), Some((10_000, 20_000)));
        assert_eq!(crop_axis(250, 500, 30), Some((7_500, 15_000)));
        assert_eq!(crop_axis(333, 1, 7), Some((2_331, 7)));
        // Clamped to the image, and nothing past its far edge.
        assert_eq!(crop_axis(-5, 2000, 4), Some((0, 4_000)));
        assert_eq!(crop_axis(900, 500, 10), Some((9_000, 1_000)));
        assert_eq!(crop_axis(1000, 1, 40), None);
        let whole = source_milli(
            PixelSize {
                width: 40,
                height: 30,
            },
            None,
        );
        assert_eq!(whole, Some([0, 0, 40_000, 30_000]));
        assert_eq!(
            source_rect([10_000, 7_500, 20_000, 15_000]),
            Some(Rect {
                x: 10.0,
                y: 7.5,
                width: 20.0,
                height: 15.0
            })
        );
    }

    #[test]
    fn each_fit_places_the_source_as_the_canvas_does() {
        let bounds = Rect {
            x: 22_000.0,
            y: 2_000.0,
            width: 18_000.0,
            height: 12_000.0,
        };
        let source = [0, 0, 40_000, 30_000];
        let wider = wider_milli(bounds.width, bounds.height, source);
        assert_eq!(wider, Some(true));
        let at = |fit| target(bounds, 40.0, 30.0, fit, wider).unwrap();
        assert_eq!(at(Fit::Stretch), bounds);
        assert_eq!(
            at(Fit::Contain),
            Rect {
                x: 23_000.0,
                y: 2_000.0,
                width: 16_000.0,
                height: 12_000.0
            }
        );
        assert_eq!(
            at(Fit::Cover),
            Rect {
                x: 22_000.0,
                y: 1_250.0,
                width: 18_000.0,
                height: 13_500.0
            }
        );
        // The same proportions: every fit is the box.
        let square = Rect {
            x: 0.0,
            y: 0.0,
            width: 6_000.0,
            height: 6_000.0,
        };
        let even = wider_milli(6_000.0, 6_000.0, [1_000, 1_000, 6_000, 6_000]);
        assert_eq!(even, None);
        assert_eq!(target(square, 6.0, 6.0, Fit::Cover, even), Some(square));
        // A third of a micrometre is rounded to whole nanometres.
        let narrow = target(square, 3.0, 1.0, Fit::Contain, Some(false)).unwrap();
        assert_eq!(narrow.height, 2_000.0);
        let tall = target(square, 1.0, 3.0, Fit::Contain, Some(true)).unwrap();
        assert_eq!(tall.x, 2_000.0);
        let odd = target(square, 7.0, 3.0, Fit::Contain, Some(false)).unwrap();
        assert_eq!(odd.y, 1_714.286);
    }
}
