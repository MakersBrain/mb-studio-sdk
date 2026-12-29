// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a font's licence lets a file do with it: the embedding permissions
//! of its OS/2 table's `fsType` (story E4-24; X5 of mb-studio's universal
//! editor plan).
//!
//! A font's author says in `fsType` whether the font may travel inside a
//! document. The OpenType specification gives its bits:
//!
//! - **The usage permissions**, bits 1 to 3 (`fsType & 0x000E`; bit 0 is
//!   reserved, and a reader ignores it): 0, installable, embedded and
//!   installed as the reader likes; 2, restricted licence, which must not
//!   be embedded at all; 4, preview and print, embedded only to view and
//!   print the document; 8, editable, embedded to view, print and edit it.
//!   For the restricted licence to apply, the field must be 2, bit 1 alone:
//!   a font that sets more than one of the bits has the least restrictive
//!   of them (OpenType 1.8, OS/2 `fsType`). So `0x0003` is restricted,
//!   where krilla, which masks with `0x000F`, reads it as installable.
//! - **Bit 8**, `0x0100`: the font must not be subset, only embedded whole.
//! - **Bit 9**, `0x0200`: only the font's bitmaps may be embedded, never its
//!   outlines.
//!
//! A font without an OS/2 table, or whose table is too short to hold
//! `fsType`, sets none of them: it is installable.
//!
//! [`FontEmbedding::embeds_in_pdf`] is spike S4's rule for a PDF, which
//! embeds every font as a subset of its outlines: a font is embedded unless
//! its usage permissions are the restricted licence, or it sets bit 8 or bit
//! 9, which the PDF backend draws as outlines instead
//! (`backend::pdf`). Story E4-30's rule for an SVG that keeps its
//! text is stricter, since an SVG is a file a reader edits: the usage
//! permissions installable (0) or editable (8), and neither bit 8 nor bit 9
//! (decision 6 of the E4 stories).

/// The usage permissions of a font with the restricted licence, which must
/// not be embedded at all.
const RESTRICTED: u16 = 0x0002;
/// The usage permissions: bits 1 to 3 of `fsType`, bit 0 being reserved.
const USAGE: u16 = 0x000E;
/// Bit 8 of `fsType`: the font must not be subset.
const NO_SUBSETTING: u16 = 0x0100;
/// Bit 9 of `fsType`: only the font's bitmaps may be embedded.
const BITMAP_ONLY: u16 = 0x0200;

/// The embedding permissions of a font: the `fsType` of its OS/2 table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FontEmbedding {
    fs_type: u16,
}

impl FontEmbedding {
    /// The permissions of the TrueType or OpenType face `sfnt`, or of the
    /// first face of a font collection: its OS/2 table's `fsType`, and 0,
    /// installable, when it has no OS/2 table or the bytes are no face.
    #[must_use]
    pub fn of(sfnt: &[u8]) -> Self {
        Self {
            fs_type: fs_type(sfnt).unwrap_or(0),
        }
    }

    /// The permissions an `fsType` of `fs_type` gives.
    #[must_use]
    pub const fn from_fs_type(fs_type: u16) -> Self {
        Self { fs_type }
    }

    /// The whole `fsType`.
    #[must_use]
    pub const fn fs_type(self) -> u16 {
        self.fs_type
    }

    /// The usage permissions, `fsType & 0x000E`: 0 installable, 2
    /// restricted licence, 4 preview and print, 8 editable; bit 0, which
    /// is reserved, is left out.
    #[must_use]
    pub const fn usage(self) -> u16 {
        self.fs_type & USAGE
    }

    /// Whether the usage permissions are the restricted licence: 2, bit 1
    /// alone.
    #[must_use]
    pub const fn restricted(self) -> bool {
        self.usage() == RESTRICTED
    }

    /// Whether bit 8 is set: the font must not be subset.
    #[must_use]
    pub const fn no_subsetting(self) -> bool {
        self.fs_type & NO_SUBSETTING != 0
    }

    /// Whether bit 9 is set: only the font's bitmaps may be embedded.
    #[must_use]
    pub const fn bitmap_only(self) -> bool {
        self.fs_type & BITMAP_ONLY != 0
    }

    /// Whether a PDF may embed a subset of the font's outlines (spike S4's
    /// rule, story E4-24): unless its usage permissions are the restricted
    /// licence, or it sets bit 8 or bit 9. So installable (0), preview and
    /// print (4) and editable (8) fonts are embedded.
    #[must_use]
    pub const fn embeds_in_pdf(self) -> bool {
        !(self.restricted() || self.no_subsetting() || self.bitmap_only())
    }
}

/// The big-endian `u16` at `offset` of `bytes`.
fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let pair = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([pair[0], pair[1]]))
}

/// The big-endian `u32` at `offset` of `bytes`.
fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let quad = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

/// The `fsType` of the face that starts at `face` in `bytes`: the `u16` at
/// byte 8 of its OS/2 table, which every version of the table has.
fn face_fs_type(bytes: &[u8], face: usize) -> Option<u16> {
    let tables = usize::from(u16_at(bytes, face.checked_add(4)?)?);
    (0..tables).find_map(|index| {
        let record = face.checked_add(12)?.checked_add(index.checked_mul(16)?)?;
        if bytes.get(record..record.checked_add(4)?)? != b"OS/2" {
            return None;
        }
        let offset = usize::try_from(u32_at(bytes, record.checked_add(8)?)?).ok()?;
        let length = u32_at(bytes, record.checked_add(12)?)?;
        // A table too short to hold `fsType` sets none of its bits.
        if length < 10 {
            return Some(0);
        }
        u16_at(bytes, offset.checked_add(8)?)
    })
}

/// The `fsType` of a face, or of a collection's first face; `None` when the
/// bytes hold no face or it has no OS/2 table.
fn fs_type(bytes: &[u8]) -> Option<u16> {
    if bytes.get(..4)? == b"ttcf" {
        // A collection: the offset of its first face's table directory.
        let first = usize::try_from(u32_at(bytes, 12)?).ok()?;
        return face_fs_type(bytes, first);
    }
    face_fs_type(bytes, 0)
}

#[cfg(test)]
mod tests {
    use super::FontEmbedding;

    /// A face whose table directory lists `tables`, each a tag and its
    /// bytes, written one after the other after the directory.
    fn face(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let count = u16::try_from(tables.len()).unwrap();
        let mut bytes = vec![0, 1, 0, 0];
        bytes.extend(count.to_be_bytes());
        bytes.extend([0; 6]);
        let mut offset = 12 + 16 * tables.len();
        let mut data: Vec<u8> = Vec::new();
        for (tag, table) in tables {
            bytes.extend(*tag);
            bytes.extend([0; 4]);
            bytes.extend(u32::try_from(offset).unwrap().to_be_bytes());
            bytes.extend(u32::try_from(table.len()).unwrap().to_be_bytes());
            data.extend(table);
            offset += table.len();
        }
        bytes.extend(data);
        bytes
    }

    /// An OS/2 table of version 0 with `fs_type`, as long as `length`.
    fn os2(fs_type: u16, length: usize) -> Vec<u8> {
        let mut table = vec![0; length.max(10)];
        table[8..10].copy_from_slice(&fs_type.to_be_bytes());
        table.truncate(length);
        table
    }

    #[test]
    fn the_fs_type_is_read_from_the_os2_table() {
        let bytes = face(&[
            (b"cmap", vec![0; 8]),
            (b"OS/2", os2(0x0204, 78)),
            (b"post", vec![0; 32]),
        ]);
        assert_eq!(FontEmbedding::of(&bytes).fs_type(), 0x0204);
        // A collection's first face.
        let mut collection = b"ttcf".to_vec();
        collection.extend([0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 16]);
        let mut shifted = face(&[(b"OS/2", os2(0x0008, 78))]);
        // The face's offsets count from the collection's start.
        shifted[20..24].copy_from_slice(&(16 + 12 + 16_u32).to_be_bytes());
        collection.extend(shifted);
        assert_eq!(FontEmbedding::of(&collection).fs_type(), 0x0008);
    }

    #[test]
    fn a_face_without_fs_type_is_installable() {
        assert_eq!(
            FontEmbedding::of(&face(&[(b"cmap", vec![0; 8])])).fs_type(),
            0
        );
        assert_eq!(
            FontEmbedding::of(&face(&[(b"OS/2", os2(2, 9))])).fs_type(),
            0
        );
        // Nine bytes, then a table whose first byte would end `fsType`.
        assert_eq!(
            FontEmbedding::of(&face(&[(b"OS/2", os2(2, 9)), (b"post", vec![2; 32])])).fs_type(),
            0
        );
        // Ten bytes hold it.
        assert_eq!(
            FontEmbedding::of(&face(&[(b"OS/2", os2(2, 10)), (b"post", vec![0; 32])])).fs_type(),
            2
        );
        assert_eq!(FontEmbedding::of(b"not a font").fs_type(), 0);
        assert_eq!(FontEmbedding::of(&[0_u8; 0]).fs_type(), 0);
        // A directory that points past the end of the bytes.
        let mut truncated = face(&[(b"OS/2", os2(2, 78))]);
        truncated.truncate(30);
        assert_eq!(FontEmbedding::of(&truncated).fs_type(), 0);
    }

    /// Spike S4's rule: drawn as outlines for usage permissions of 2 alone,
    /// reserved bit 0 aside, or bit 8 or bit 9; embedded for 0, 4 and 8,
    /// and for a font that sets several usage bits, which has the least
    /// restrictive of them.
    #[test]
    fn a_pdf_embeds_every_font_but_a_restricted_unsubsettable_or_bitmap_only_one() {
        for fs_type in [
            0x0002, 0x0003, 0x0102, 0x0200, 0x0100, 0x0108, 0x0204, 0x0302,
        ] {
            assert!(
                !FontEmbedding::from_fs_type(fs_type).embeds_in_pdf(),
                "{fs_type:#06x}"
            );
        }
        for fs_type in [
            0x0000, 0x0001, 0x0004, 0x0005, 0x0008, 0x0006, 0x000A, 0x000C, 0x4000,
        ] {
            assert!(
                FontEmbedding::from_fs_type(fs_type).embeds_in_pdf(),
                "{fs_type:#06x}"
            );
        }
        let embedding = FontEmbedding::from_fs_type(0x0302);
        assert_eq!(embedding.usage(), 2);
        assert_eq!(FontEmbedding::from_fs_type(0x0003).usage(), 2);
        assert_eq!(FontEmbedding::from_fs_type(0x000F).usage(), 0x000E);
        assert!(embedding.restricted() && embedding.no_subsetting() && embedding.bitmap_only());
    }
}
