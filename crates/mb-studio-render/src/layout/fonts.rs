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
use crate::store::{MAX_RESOURCE_BYTES, ResourceStore, sha256_hex};
use crate::woff::declared_sfnt_size;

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
    ///
    /// The store checked its bytes' hash when they were put. The document's
    /// own data is checked here: the engine keeps a face under its hash for
    /// every later layout, so bytes that do not have it, in a document no
    /// one validated, must not stand in for the face that does.
    fn bytes(&self, sha256: &str) -> Result<Vec<u8>, LayoutErrorCode> {
        if let Some(stored) = self.store.and_then(|store| store.get(sha256)) {
            return Ok(stored.bytes.to_vec());
        }
        let data = self
            .embedded(sha256)
            .ok_or(LayoutErrorCode::ResourceMissing)?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| LayoutErrorCode::FontUnreadable)?;
        if sha256_hex(&bytes) != sha256 {
            return Err(LayoutErrorCode::ResourceHashMismatch);
        }
        Ok(bytes)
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
    /// Its sfnt bytes, which the font collection shares, and which the
    /// scene reads its glyphs' outlines and its underline from (story
    /// E4-12, [`TextEngine::face_data`](super::TextEngine::face_data)).
    pub(super) data: Arc<Vec<u8>>,
}

/// The faces an engine holds, by the SHA-256 of their resource, and the
/// resources whose bytes are no face it lays out.
#[derive(Debug, Default)]
pub(super) struct Faces {
    faces: HashMap<Arc<str>, Face>,
    /// Why each such resource is refused. Its bytes are the ones its hash
    /// names, so it is refused the same way every time, without being
    /// unwrapped again.
    refused: HashMap<Arc<str>, LayoutErrorCode>,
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
        if let Some(&code) = self.refused.get(sha256) {
            return Err(code);
        }
        if !self.faces.contains_key(sha256) {
            // A source's data that is not base64 or lacks the hash is the
            // source's fault, so only the bytes' own refusals are kept.
            let bytes = sources.bytes(sha256)?;
            match sfnt(bytes).and_then(|bytes| register(fonts, sha256, bytes)) {
                Ok(face) => {
                    self.faces.insert(Arc::clone(&face.family), face);
                }
                Err(code) => {
                    self.refused.insert(Arc::from(sha256), code);
                    return Err(code);
                }
            }
        }
        Ok(())
    }

    /// The face of the resource `sha256`, which the engine holds.
    pub(super) fn get(&self, sha256: &str) -> Option<&Face> {
        self.faces.get(sha256)
    }
}

/// The sfnt face inside `bytes`: a WOFF or WOFF2 face unwrapped with wuff,
/// as v5 unwraps one (`v5/render.rs`, `sfnt_bytes`), the first face of a
/// collection on its own, any other bytes as they are; given a `name` table
/// if it has none ([`with_name_table`]).
fn sfnt(bytes: Vec<u8>) -> Result<Vec<u8>, LayoutErrorCode> {
    let bytes = unwrap_woff(bytes)?;
    let bytes = if bytes.starts_with(b"ttcf") {
        first_face(&bytes)?
    } else {
        bytes
    };
    Ok(with_name_table(bytes))
}

/// A `name` table without a name: format 0, no records, its strings at 6.
const EMPTY_NAME: [u8; 6] = [0, 0, 0, 0, 0, 6];

/// The face `bytes` with an empty `name` table added when it has none, so
/// that fontique, which passes over a face without one (`scan.rs`,
/// `scan_font`), registers it: the family it is registered under is its
/// resource's SHA-256, not a name it carries, and v5 draws such a face (the
/// corpus's demo face, of the `text` and `resources` goldens, has none;
/// story E4-12). Its tables keep their order, the new record goes where its
/// tag sorts, and each table is padded to 4 bytes. Bytes whose table
/// directory cannot be read are returned as they are, for the collection
/// to refuse.
fn with_name_table(bytes: Vec<u8>) -> Vec<u8> {
    let be32 = |field: &[u8]| u32::from_be_bytes([field[0], field[1], field[2], field[3]]);
    let Some(tables) = bytes
        .get(4..6)
        .map(|count| usize::from(u16::from_be_bytes([count[0], count[1]])))
    else {
        return bytes;
    };
    let Some(directory) = bytes.get(..12 + 16 * tables) else {
        return bytes;
    };
    let records = directory[12..].as_chunks::<16>().0;
    if records.iter().any(|record| &record[..4] == b"name") {
        return bytes;
    }
    let mut parts: Vec<([u8; 4], [u8; 4], &[u8])> = Vec::with_capacity(tables + 1);
    for record in records {
        let Some(table) = bytes
            .get(be32(&record[8..12]) as usize..)
            .and_then(|rest| rest.get(..be32(&record[12..16]) as usize))
        else {
            return bytes;
        };
        let tag = [record[0], record[1], record[2], record[3]];
        let checksum = [record[4], record[5], record[6], record[7]];
        parts.push((tag, checksum, table));
    }
    let at = parts.partition_point(|(tag, ..)| tag.as_slice() < b"name".as_slice());
    let checksum = EMPTY_NAME
        .chunks(4)
        .map(|word| {
            let mut padded = [0; 4];
            padded[..word.len()].copy_from_slice(word);
            u32::from_be_bytes(padded)
        })
        .fold(0u32, u32::wrapping_add);
    parts.insert(at, (*b"name", checksum.to_be_bytes(), &EMPTY_NAME));
    let count = parts.len() as u16;
    // The binary search fields of the sfnt header.
    let entry_selector = count.ilog2() as u16;
    let search_range = (1u16 << entry_selector) * 16;
    let mut out = Vec::with_capacity(bytes.len() + 16 + 8);
    out.extend_from_slice(&directory[..4]);
    for field in [
        count,
        search_range,
        entry_selector,
        count * 16 - search_range,
    ] {
        out.extend_from_slice(&field.to_be_bytes());
    }
    let mut offset = 12 + 16 * parts.len() as u32;
    for (tag, checksum, table) in &parts {
        out.extend_from_slice(tag);
        out.extend_from_slice(checksum);
        out.extend_from_slice(&offset.to_be_bytes());
        out.extend_from_slice(&(table.len() as u32).to_be_bytes());
        offset += (table.len() as u32).next_multiple_of(4);
    }
    for (_, _, table) in &parts {
        out.extend_from_slice(table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// The sfnt inside a WOFF or WOFF2 file, any other bytes as they are.
fn unwrap_woff(bytes: Vec<u8>) -> Result<Vec<u8>, LayoutErrorCode> {
    if matches!(bytes.first_chunk::<4>(), Some(b"wOFF" | b"wOF2")) {
        // wuff sizes its buffers by the file's headers, so a small file that
        // claims gigabytes is refused before it is decompressed.
        let declared = declared_sfnt_size(&bytes).ok_or(LayoutErrorCode::FontUnreadable)?;
        if declared > MAX_RESOURCE_BYTES as u64 {
            return Err(LayoutErrorCode::FontTooLarge);
        }
    }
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

/// The first face of the font collection `bytes`, as a font file of its
/// own: its sfnt header, its table records, and its tables, each padded to
/// 4 bytes. v5 draws a collection's first face, and parley must not see the
/// others: fontique registers every face of a collection in the family, and
/// falls back from face to face as CSS falls back through composite faces,
/// so a character the first face lacks would be drawn from the next.
fn first_face(bytes: &[u8]) -> Result<Vec<u8>, LayoutErrorCode> {
    let unreadable = || LayoutErrorCode::FontUnreadable;
    let be32 = |field: &[u8]| u32::from_be_bytes([field[0], field[1], field[2], field[3]]);
    // `ttcf`, the version, how many faces, then each face's offset.
    let collection = bytes.get(..16).ok_or_else(unreadable)?;
    if be32(&collection[8..12]) == 0 {
        return Err(unreadable());
    }
    // The face's sfnt header, with its table count at 4, then 16 bytes per
    // table: tag, checksum, offset and length.
    let face = bytes
        .get(be32(&collection[12..16]) as usize..)
        .ok_or_else(unreadable)?;
    let tables = face
        .get(4..6)
        .map(|count| usize::from(u16::from_be_bytes([count[0], count[1]])))
        .ok_or_else(unreadable)?;
    let directory = face.get(..12 + 16 * tables).ok_or_else(unreadable)?;
    let records = || directory[12..].as_chunks::<16>().0.iter();
    let length = |record: &[u8; 16]| be32(&record[12..16]);
    // A record may name a table another names too: the face must still fit
    // where an unwrapped face does.
    let size = directory.len() as u64
        + records()
            .map(|record| u64::from(length(record)).next_multiple_of(4))
            .sum::<u64>();
    if size > MAX_RESOURCE_BYTES as u64 {
        return Err(LayoutErrorCode::FontTooLarge);
    }
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(&directory[..12]);
    let mut at = directory.len() as u32;
    for record in records() {
        out.extend_from_slice(&record[..8]);
        out.extend_from_slice(&at.to_be_bytes());
        out.extend_from_slice(&record[12..16]);
        at += length(record).next_multiple_of(4);
    }
    for record in records() {
        let table = bytes
            .get(be32(&record[8..12]) as usize..)
            .and_then(|rest| rest.get(..length(record) as usize))
            .ok_or_else(unreadable)?;
        out.extend_from_slice(table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    Ok(out)
}

/// Registers the face of `bytes`, a single face, in `fonts` under the
/// family `sha256`.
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
    let info = registered
        .iter()
        .flat_map(|(_, infos)| infos)
        .next()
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
        data,
    })
}
