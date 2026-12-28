// SPDX-License-Identifier: AGPL-3.0-or-later
//! The faces a layout reads: each font resource unwrapped once, and
//! registered in parley's font collection under a family of its own.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use parley::fontique::{Blob, FontInfoOverride};
use parley::{FontContext, FontStyle, FontWeight, FontWidth};

use super::error::LayoutErrorCode;
use super::types::Hyphen;
use crate::model::Resource;
use crate::store::{MAX_RESOURCE_BYTES, ResourceStore};

/// Where a layout reads the bytes of the fonts' resources from: the
/// resource store first, then the `dataBase64` of the document's own
/// resources (a flat `.mbs.json` file). The engine never fetches a
/// resource.
#[derive(Debug, Clone, Copy, Default)]
pub struct FontSources<'a> {
    /// The store, which holds a package's resources and the ones the page
    /// sent apart from its document (story E2-35).
    pub store: Option<&'a ResourceStore>,
    /// The document's resources. A resource whose `dataBase64` is absent or
    /// empty leaves its bytes to the store.
    pub resources: &'a [Resource],
}

impl FontSources<'_> {
    /// The resource's own data in the document, if it has any.
    fn embedded(&self, sha256: &str) -> Option<&str> {
        self.resources
            .iter()
            .filter(|resource| resource.sha256.as_str() == sha256)
            .find_map(|resource| {
                resource
                    .data_base64
                    .as_deref()
                    .filter(|data| !data.is_empty())
            })
    }

    /// Whether either source holds the resource whose SHA-256 is `sha256`.
    /// The engine asks on every layout, even for a face it holds, so that a
    /// layout's result does not hang on the ones before it.
    pub(super) fn holds(&self, sha256: &str) -> bool {
        self.store.is_some_and(|store| store.contains(sha256)) || self.embedded(sha256).is_some()
    }

    /// The bytes of the resource whose SHA-256 is `sha256`, if either source
    /// holds them. They are copied once, when the engine first meets the
    /// face; a face it holds is never read again.
    fn bytes(&self, sha256: &str) -> Result<Vec<u8>, LayoutErrorCode> {
        if let Some(stored) = self.store.and_then(|store| store.get(sha256)) {
            return Ok(stored.bytes.to_vec());
        }
        let data = self
            .embedded(sha256)
            .ok_or(LayoutErrorCode::ResourceMissing)?;
        // A validated document's data is base64 of the bytes its sha256 names.
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| LayoutErrorCode::FontUnreadable)
    }
}

/// One face, registered in the font collection.
#[derive(Debug)]
pub(super) struct Face {
    /// The family it is registered under: the SHA-256 of its resource, so
    /// that a run's font selects exactly its face, whatever family name the
    /// face carries and whatever other faces the documents bring.
    pub(super) family: Arc<str>,
    /// The face's own attributes, which a run asks for, so that parley
    /// selects it as it is, synthesising nothing.
    pub(super) weight: FontWeight,
    pub(super) style: FontStyle,
    pub(super) width: FontWidth,
    /// What a line that wraps at a soft hyphen ends with in this face, and
    /// that character's glyph.
    pub(super) hyphen: Hyphen,
    pub(super) hyphen_glyph: Option<u32>,
}

/// The faces an engine holds, by the SHA-256 of their resource.
#[derive(Debug, Default)]
pub(super) struct Faces {
    faces: HashMap<Arc<str>, Face>,
}

impl Faces {
    /// Makes sure the engine holds the face of the resource `sha256`, which
    /// `sources` must hold: registers it in `fonts` if the engine does not
    /// hold it yet.
    pub(super) fn load(
        &mut self,
        fonts: &mut FontContext,
        sha256: &str,
        sources: &FontSources<'_>,
    ) -> Result<(), LayoutErrorCode> {
        if !sources.holds(sha256) {
            return Err(LayoutErrorCode::ResourceMissing);
        }
        if !self.faces.contains_key(sha256) {
            let face = register(fonts, sha256, sfnt(sources.bytes(sha256)?)?)?;
            self.faces.insert(Arc::clone(&face.family), face);
        }
        Ok(())
    }

    /// The face of the resource `sha256`, which the engine holds.
    pub(super) fn get(&self, sha256: &str) -> Option<&Face> {
        self.faces.get(sha256)
    }
}

/// The sfnt face inside `bytes`: a WOFF or WOFF2 face unwrapped with wuff,
/// as v5 unwraps one (`v5/render.rs`, `sfnt_bytes`), any other bytes as
/// they are.
fn sfnt(bytes: Vec<u8>) -> Result<Vec<u8>, LayoutErrorCode> {
    let unwrapped = match bytes.first_chunk::<4>() {
        Some(b"wOFF") => {
            wuff::decompress_woff1(&bytes).map_err(|_| LayoutErrorCode::FontUnreadable)?
        }
        Some(b"wOF2") => {
            wuff::decompress_woff2(&bytes).map_err(|_| LayoutErrorCode::FontUnreadable)?
        }
        _ => return Ok(bytes),
    };
    // A compressed face must not expand past what the store holds of one
    // resource.
    if unwrapped.len() > MAX_RESOURCE_BYTES {
        return Err(LayoutErrorCode::FontTooLarge);
    }
    Ok(unwrapped)
}

/// Registers the face of `bytes`, the first of a collection, in `fonts`
/// under the family `sha256`.
fn register(
    fonts: &mut FontContext,
    sha256: &str,
    bytes: Vec<u8>,
) -> Result<Face, LayoutErrorCode> {
    let data = Arc::new(bytes);
    let registered = fonts.collection.register_fonts(
        Blob::new(Arc::clone(&data) as Arc<dyn AsRef<[u8]> + Send + Sync>),
        Some(FontInfoOverride {
            family_name: Some(sha256),
            ..FontInfoOverride::default()
        }),
    );
    // Every face of a collection joins the family; runs select the first,
    // the one v5 draws.
    let info = registered
        .iter()
        .flat_map(|(_, infos)| infos)
        .min_by_key(|info| info.index())
        .ok_or(LayoutErrorCode::FontUnreadable)?;
    let charmap = info.charmap_index().charmap(&data);
    let glyph = |character: char| {
        charmap
            .as_ref()
            .and_then(|charmap| charmap.map(character))
            .filter(|&glyph| glyph != 0)
    };
    // As the fork's breaker chooses (`soft_hyphen_edit`, parley's
    // `layout/line_break.rs`).
    let (hyphen, hyphen_glyph) = match (glyph('\u{2010}'), glyph('-')) {
        (Some(glyph), _) => (Hyphen::Hyphen, Some(glyph)),
        (None, Some(glyph)) => (Hyphen::HyphenMinus, Some(glyph)),
        (None, None) => (Hyphen::None, None),
    };
    Ok(Face {
        family: Arc::from(sha256),
        weight: info.weight(),
        style: info.style(),
        width: info.width(),
        hyphen,
        hyphen_glyph,
    })
}
