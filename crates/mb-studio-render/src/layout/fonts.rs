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
            match sfnt(bytes).and_then(|bytes| register(fonts, sha256, Arc::new(bytes))) {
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

    /// How many faces it holds.
    pub(super) fn len(&self) -> usize {
        self.faces.len()
    }

    /// Drops the faces and refusals of the resources `keep` does not keep,
    /// and returns how many faces it dropped. The font collection still
    /// holds them until [`register_again`](Self::register_again) registers
    /// the others in a new one.
    pub(super) fn retain(&mut self, keep: &impl Fn(&str) -> bool) -> usize {
        let before = self.faces.len();
        self.faces.retain(|sha256, _| keep(sha256));
        self.refused.retain(|sha256, _| keep(sha256));
        before - self.faces.len()
    }

    /// Registers every face it holds in `fonts`, a new font context, from
    /// the face's own bytes, as [`load`](Self::load) registered it.
    pub(super) fn register_again(&mut self, fonts: &mut FontContext) {
        let faces = std::mem::take(&mut self.faces);
        for (sha256, face) in faces {
            // The bytes registered once already, so they register again.
            if let Ok(face) = register(fonts, &sha256, face.data) {
                self.faces.insert(sha256, face);
            }
        }
    }
}

/// The sfnt face inside `bytes`: a WOFF or WOFF2 face unwrapped with wuff,
/// as v5 unwraps one (`v5/render.rs`, `sfnt_bytes`), the first face of a
/// collection on its own, any other bytes as they are; given a `name` table
/// if it has none ([`with_name_table`]).
pub(super) fn sfnt(bytes: Vec<u8>) -> Result<Vec<u8>, LayoutErrorCode> {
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

/// The most tables a face given a `name` table may have, the new one
/// included: the sfnt header's `searchRange`, 16 times the largest power of
/// two not above the count, and its `rangeShift`, 16 times the count less
/// `searchRange`, are 16-bit numbers, which 4,095 tables keep them within.
const MAX_TABLES_WITH_NAME: usize = 4095;

/// The face `bytes` with an empty `name` table added when it has none, so
/// that fontique, which passes over a face without one (`scan.rs`,
/// `scan_font`), registers it: the family it is registered under is its
/// resource's SHA-256, not a name it carries, and v5 draws such a face (the
/// corpus's demo face, of the `text` and `resources` goldens, has none;
/// story E4-12).
///
/// The new record goes where its tag sorts, every other table stays where
/// it is, one record further on, and the new table goes last, padded to 4
/// bytes, so that the face grows by at most 32 bytes however its records
/// share their tables. Bytes whose table directory cannot be read, whose
/// tables do not lie past their directory, or that have more tables than a
/// header can count with one more, are returned as they are, for the
/// collection to refuse as it refuses any face without a `name` table.
fn with_name_table(bytes: Vec<u8>) -> Vec<u8> {
    let be32 = |field: &[u8]| u32::from_be_bytes([field[0], field[1], field[2], field[3]]);
    let Some(tables) = bytes
        .get(4..6)
        .map(|count| usize::from(u16::from_be_bytes([count[0], count[1]])))
    else {
        return bytes;
    };
    if tables >= MAX_TABLES_WITH_NAME {
        return bytes;
    }
    // At most 12 + 16 * 4,094 bytes.
    let end = 12 + 16 * tables;
    let Some(directory) = bytes.get(..end) else {
        return bytes;
    };
    let records = directory[12..].as_chunks::<16>().0;
    if records.iter().any(|record| &record[..4] == b"name") {
        return bytes;
    }
    // Each table must lie in the bytes past the directory, so that it moves
    // whole with them; an empty one may lie anywhere in them.
    let in_place = records.iter().all(|record| {
        let offset = be32(&record[8..12]) as usize;
        let length = be32(&record[12..16]) as usize;
        offset
            .checked_add(length)
            .is_some_and(|table_end| table_end <= bytes.len() && (length == 0 || offset >= end))
    });
    if !in_place {
        return bytes;
    }
    // The new record moves every table along by 16 bytes, and the new table
    // goes past them all: their offsets must stay 32-bit numbers.
    let name_at = (bytes.len() + 16).next_multiple_of(4);
    let Ok(name_offset) = u32::try_from(name_at) else {
        return bytes;
    };
    let count = tables + 1;
    // The binary search fields of the sfnt header, each a 16-bit number for
    // at most 4,095 tables.
    let entry_selector = count.ilog2();
    let search_range = (1usize << entry_selector) * 16;
    let header = [
        count,
        search_range,
        entry_selector as usize,
        count * 16 - search_range,
    ]
    .map(|field| u16::try_from(field).ok());
    let [
        Some(count),
        Some(search_range),
        Some(entry_selector),
        Some(range_shift),
    ] = header
    else {
        return bytes;
    };
    let checksum = EMPTY_NAME
        .chunks(4)
        .map(|word| {
            let mut padded = [0; 4];
            padded[..word.len()].copy_from_slice(word);
            u32::from_be_bytes(padded)
        })
        .fold(0u32, u32::wrapping_add);
    let mut name = [0; 16];
    name[..4].copy_from_slice(b"name");
    name[4..8].copy_from_slice(&checksum.to_be_bytes());
    name[8..12].copy_from_slice(&name_offset.to_be_bytes());
    name[12..].copy_from_slice(&(EMPTY_NAME.len() as u32).to_be_bytes());
    let at = records.partition_point(|record| &record[..4] < b"name".as_slice());
    let mut out = Vec::with_capacity(name_at + EMPTY_NAME.len().next_multiple_of(4));
    out.extend_from_slice(&directory[..4]);
    for field in [count, search_range, entry_selector, range_shift] {
        out.extend_from_slice(&field.to_be_bytes());
    }
    for (index, record) in records.iter().enumerate() {
        if index == at {
            out.extend_from_slice(&name);
        }
        // At most the bytes' length, which `name_offset` holds less 16.
        let offset = be32(&record[8..12]) + 16;
        out.extend_from_slice(&record[..8]);
        out.extend_from_slice(&offset.to_be_bytes());
        out.extend_from_slice(&record[12..16]);
    }
    if at == records.len() {
        out.extend_from_slice(&name);
    }
    out.extend_from_slice(&bytes[end..]);
    out.resize(name_at, 0);
    out.extend_from_slice(&EMPTY_NAME);
    out.resize(out.len().next_multiple_of(4), 0);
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

/// Registers the face of `data`, a single face, in `fonts` under the
/// family `sha256`.
fn register(
    fonts: &mut FontContext,
    sha256: &str,
    data: Arc<Vec<u8>>,
) -> Result<Face, LayoutErrorCode> {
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

#[cfg(test)]
mod tests {
    use read_fonts::{FontRef, TableProvider};

    use super::{EMPTY_NAME, with_name_table};

    const BOOK: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/layout/fonts/dejavu-sans-400.ttf"
    );

    /// A face of `tables` tables and no `name` table: 0x00010000, the count
    /// and its search fields left 0, then for each table a distinct tag in
    /// order, no checksum, and `table` bytes at `offset`, past the records
    /// when `offset` is `None`; each record names the same bytes.
    fn nameless(tables: u16, table: usize, offset: Option<u32>) -> Vec<u8> {
        let end = 12 + 16 * u32::from(tables);
        let mut bytes = vec![0, 1, 0, 0];
        bytes.extend_from_slice(&tables.to_be_bytes());
        bytes.extend_from_slice(&[0; 6]);
        for index in 0..u32::from(tables) {
            let tag = [
                b'a' + (index / 6760 % 26) as u8,
                b'a' + (index / 260 % 26) as u8,
                b'a' + (index / 10 % 26) as u8,
                b'0' + (index % 10) as u8,
            ];
            bytes.extend_from_slice(&tag);
            bytes.extend_from_slice(&[0; 4]);
            bytes.extend_from_slice(&offset.unwrap_or(end).to_be_bytes());
            bytes.extend_from_slice(&(table as u32).to_be_bytes());
        }
        bytes.resize(bytes.len() + table, 7);
        bytes
    }

    /// The Book face without its `name` table: its record dropped and its
    /// count one less, its tables where they were.
    fn book_without_name() -> Vec<u8> {
        let book = std::fs::read(BOOK).unwrap();
        let tables = usize::from(u16::from_be_bytes([book[4], book[5]]));
        let mut bytes = book[..4].to_vec();
        bytes.extend_from_slice(&(tables as u16 - 1).to_be_bytes());
        bytes.extend_from_slice(&book[6..12]);
        for record in book[12..12 + 16 * tables].chunks(16) {
            if &record[..4] != b"name" {
                bytes.extend_from_slice(record);
            }
        }
        // The tables stay at their offsets: one record's 16 bytes of zeros
        // stand where the dropped record ended the directory.
        bytes.extend_from_slice(&[0; 16]);
        bytes.extend_from_slice(&book[12 + 16 * tables..]);
        bytes
    }

    /// A face given a `name` table keeps every table's bytes, gains the
    /// empty one in tag order, and has the header's search fields that the
    /// OpenType specification gives its count.
    #[test]
    fn a_face_without_a_name_table_gains_an_empty_one_and_keeps_its_tables() {
        let book = std::fs::read(BOOK).unwrap();
        let nameless = book_without_name();
        let before = FontRef::new(&nameless).unwrap();
        assert!(before.name().is_err());
        let named = with_name_table(nameless.clone());
        assert!(named.len() <= nameless.len() + 32);
        let after = FontRef::new(&named).unwrap();
        let count = u16::from_be_bytes([named[4], named[5]]);
        assert_eq!(count, before.table_directory.num_tables() + 1);
        let header: Vec<u16> = named[6..12]
            .chunks(2)
            .map(|field| u16::from_be_bytes([field[0], field[1]]))
            .collect();
        let power = 1u16 << count.ilog2();
        assert_eq!(
            header,
            [power * 16, count.ilog2() as u16, (count - power) * 16]
        );
        let tags: Vec<_> = after
            .table_directory
            .table_records()
            .iter()
            .map(|record| record.tag())
            .collect();
        assert!(tags.is_sorted());
        for record in before.table_directory.table_records() {
            let bytes = |font: &FontRef<'_>| {
                font.table_data(record.tag())
                    .map(|data| data.as_bytes().to_vec())
            };
            assert_eq!(bytes(&after), bytes(&before));
        }
        let name = after
            .table_data(read_fonts::types::Tag::new(b"name"))
            .unwrap();
        assert_eq!(name.as_bytes(), EMPTY_NAME);
        assert_eq!(after.name().unwrap().name_record().len(), 0);
        // A face with a name table is left as it is.
        assert_eq!(with_name_table(book.clone()), book);
    }

    /// The face grows by one record and the new table however many
    /// records share one table, as many as a header can count.
    #[test]
    fn records_sharing_a_table_grow_the_face_by_one_record_and_a_table() {
        let shared = nameless(4094, 1 << 20, None);
        let named = with_name_table(shared.clone());
        assert_eq!(named.len(), shared.len() + 16 + 8);
        assert_eq!(u16::from_be_bytes([named[4], named[5]]), 4095);
        assert_eq!(
            named[6..12],
            [0x80, 0x00, 0x00, 0x0b, 0x7f, 0xf0],
            "searchRange 32,768, entrySelector 11, rangeShift 32,752"
        );
    }

    /// Bytes the header could not count with one more table, or whose
    /// tables do not lie past their directory, are left as they are, for
    /// the collection to refuse: 4,095 tables and more, and in every build
    /// with no arithmetic that overflows.
    #[test]
    fn faces_it_cannot_rewrite_are_left_as_they_are() {
        for tables in [4095, 4096, 65_535] {
            let bytes = nameless(tables, 0, None);
            assert_eq!(with_name_table(bytes.clone()), bytes, "{tables} tables");
        }
        // A table over the directory, a table past the end, a directory cut
        // short, and no header.
        let over = nameless(3, 8, Some(4));
        assert_eq!(with_name_table(over.clone()), over);
        let past = nameless(3, 8, Some(1 << 30));
        assert_eq!(with_name_table(past.clone()), past);
        let short = nameless(3, 0, None)[..30].to_vec();
        assert_eq!(with_name_table(short.clone()), short);
        assert_eq!(with_name_table(vec![0, 1]), [0, 1]);
        // An empty table may lie anywhere in the bytes.
        let empty = nameless(3, 0, Some(0));
        assert_ne!(with_name_table(empty.clone()), empty);
    }
}
