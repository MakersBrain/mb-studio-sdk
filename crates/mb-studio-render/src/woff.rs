// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a WOFF or WOFF2 file says its sfnt face unwraps to, read from its
//! headers before anything is decompressed.
//!
//! wuff sizes its buffers by those headers: a 76-byte WOFF file that claims
//! a 4 GiB table makes `decompress_woff1` reserve 4 GiB, and a 1 MB one whose
//! table inflates to 1 GiB fills it. A caller checks
//! [`declared_sfnt_size`] against its own limit first, and refuses the face
//! without decompressing it. The text layout does (`layout::fonts`), with
//! the store's limit, and so does v5's `sfnt_bytes`, with its
//! decoded-resource budget.

/// The most bytes the sfnt face inside the WOFF or WOFF2 file `bytes` can
/// unwrap to, by the file's own headers: the largest of the header's
/// `totalSfntSize`, the size of the sfnt its table directory describes (the
/// sfnt or collection header, 16 bytes per table, and each table's
/// `origLength` padded to 4 bytes), and, for WOFF2, the size of the
/// decompressed table data. `None` when `bytes` is not a WOFF or WOFF2 file,
/// or its header or directory is cut short or malformed; such a file is
/// unreadable anyway, and wuff refuses it.
///
/// The bound is on the file's word: a well-formed file unwraps to at most
/// this much, and wuff refuses a WOFF table that inflates to more or less
/// than its `origLength`. WOFF2's `glyf` transform is the exception, whose
/// rebuilt table wuff bounds only by its own limits, so a caller still
/// checks the unwrapped length.
pub(crate) fn declared_sfnt_size(bytes: &[u8]) -> Option<u64> {
    match bytes.first_chunk::<4>()? {
        b"wOFF" => woff1(bytes),
        b"wOF2" => woff2(bytes),
        _ => None,
    }
}

/// The sfnt header of a single face: its version, its table count, three
/// search fields, then 16 bytes per table.
const SFNT_HEADER: u64 = 12;
const TABLE_RECORD: u64 = 16;

/// WOFF 1.0: a 44-byte header, then 20 bytes per table: tag, offset,
/// `compLength`, `origLength` and `origChecksum`.
fn woff1(bytes: &[u8]) -> Option<u64> {
    let mut reader = Reader { bytes, at: 12 };
    let tables = reader.u16()?;
    let total = u64::from(Reader { bytes, at: 16 }.u32()?);
    let mut size = SFNT_HEADER + TABLE_RECORD * u64::from(tables);
    for table in 0..usize::from(tables) {
        let orig_length = Reader {
            bytes,
            at: 44 + 20 * table + 12,
        }
        .u32()?;
        size += padded(orig_length);
    }
    Some(size.max(total))
}

/// WOFF 2.0: a 48-byte header, then a table directory of variable length,
/// then, for a collection, the collection directory.
fn woff2(bytes: &[u8]) -> Option<u64> {
    let flavor = Reader { bytes, at: 4 }.u32()?;
    let tables = Reader { bytes, at: 12 }.u16()?;
    let total = u64::from(Reader { bytes, at: 16 }.u32()?);
    let mut reader = Reader { bytes, at: 48 };
    let mut padded_tables = 0;
    let mut stream = 0;
    for _ in 0..tables {
        let flags = reader.u8()?;
        let tag = match flags & 0x3f {
            63 => reader.u32()?.to_be_bytes(),
            10 => *b"glyf",
            11 => *b"loca",
            _ => [0; 4],
        };
        let orig_length = reader.base128()?;
        // As wuff reads it (`is_transformed`), and Google's reference
        // decoder: `glyf` and `loca` are transformed in version 0 alone
        // (3 is their null transform, and 1 and 2, reserved, are read as it
        // too), other tables in any version but 0; a transformed table gives
        // the length of its stream. Read otherwise, the rest of the
        // directory is read out of step with wuff's.
        let version = flags >> 6;
        let transformed = if matches!(&tag, b"glyf" | b"loca") {
            version == 0
        } else {
            version != 0
        };
        let stream_length = if transformed {
            reader.base128()?
        } else {
            orig_length
        };
        padded_tables += padded(orig_length);
        stream += u64::from(stream_length);
    }
    let header = if flavor == u32::from_be_bytes(*b"ttcf") {
        // The collection directory: its version, how many faces, then each
        // face's table count, flavor and table indices. The sfnt collection
        // header takes 12 bytes, 4 per face, and 12 more in version 2;
        // each face's own header and records follow.
        let _version = reader.u32()?;
        let faces = reader.u255()?;
        let mut header = 24 + 4 * u64::from(faces);
        for _ in 0..faces {
            let face_tables = reader.u255()?;
            let _flavor = reader.u32()?;
            for _ in 0..face_tables {
                reader.u255()?;
            }
            header += SFNT_HEADER + TABLE_RECORD * u64::from(face_tables);
        }
        header
    } else {
        SFNT_HEADER + TABLE_RECORD * u64::from(tables)
    };
    Some((header + padded_tables).max(total).max(stream))
}

/// A table's length padded to 4 bytes, as the sfnt stores it.
fn padded(length: u32) -> u64 {
    u64::from(length).next_multiple_of(4)
}

/// Reads big-endian values from `bytes`, from `at` on.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.at.checked_add(N)?;
        let taken = self.bytes.get(self.at..end)?.try_into().ok()?;
        self.at = end;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_be_bytes)
    }

    /// WOFF2's `UIntBase128`: at most five bytes, seven bits each, with no
    /// leading zero byte and nothing past 32 bits.
    fn base128(&mut self) -> Option<u32> {
        let mut value: u32 = 0;
        for index in 0..5 {
            let byte = self.u8()?;
            if (index == 0 && byte == 0x80) || value & 0xfe00_0000 != 0 {
                return None;
            }
            value = (value << 7) | u32::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    /// WOFF2's `255UInt16`.
    fn u255(&mut self) -> Option<u16> {
        match self.u8()? {
            253 => self.u16(),
            254 => self.u8().map(|byte| u16::from(byte) + 506),
            255 => self.u8().map(|byte| u16::from(byte) + 253),
            code => Some(u16::from(code)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::declared_sfnt_size;

    /// A WOFF 1.0 file with one table of `orig_length` bytes and the
    /// header's `totalSfntSize`, its table data a zlib stream of 16 zero
    /// bytes.
    fn woff1(total: u32, orig_length: u32) -> Vec<u8> {
        let data = [
            0x78, 0x9c, 0x63, 0x60, 0x40, 0x05, 0x00, 0x00, 0x10, 0x00, 0x01,
        ];
        let mut file = Vec::new();
        file.extend_from_slice(b"wOFF");
        file.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
        file.extend_from_slice(&76_u32.to_be_bytes());
        file.extend_from_slice(&1_u16.to_be_bytes());
        file.extend_from_slice(&0_u16.to_be_bytes());
        file.extend_from_slice(&total.to_be_bytes());
        file.extend_from_slice(&1_u16.to_be_bytes());
        file.extend_from_slice(&[0; 22]);
        file.extend_from_slice(b"zzzz");
        file.extend_from_slice(&64_u32.to_be_bytes());
        file.extend_from_slice(&(data.len() as u32).to_be_bytes());
        file.extend_from_slice(&orig_length.to_be_bytes());
        file.extend_from_slice(&0_u32.to_be_bytes());
        file.extend_from_slice(&data);
        file.resize(76, 0);
        file
    }

    #[test]
    fn a_woff_file_declares_its_header_and_its_tables() {
        // The 76-byte file of the E4-09 review, which claims 4 GiB.
        assert_eq!(
            declared_sfnt_size(&woff1(0xf000_001c, 0xf000_0000)),
            Some(0xf000_001c)
        );
        // A header that understates the table counts the table.
        assert_eq!(
            declared_sfnt_size(&woff1(16, 1 << 30)),
            Some(28 + (1 << 30))
        );
        assert_eq!(declared_sfnt_size(&woff1(44, 16)), Some(44));
        // A directory cut short is unreadable.
        assert_eq!(declared_sfnt_size(&woff1(44, 16)[..58]), None);
        assert_eq!(declared_sfnt_size(b"wOFF"), None);
        assert_eq!(declared_sfnt_size(b"\0\x01\0\0 a TrueType face"), None);
    }

    /// A WOFF2 file's header and directory, with `entries` after the
    /// 48-byte header.
    fn woff2(flavor: &[u8; 4], tables: u16, total: u32, entries: &[u8]) -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"wOF2");
        file.extend_from_slice(flavor);
        file.extend_from_slice(&0_u32.to_be_bytes());
        file.extend_from_slice(&tables.to_be_bytes());
        file.extend_from_slice(&0_u16.to_be_bytes());
        file.extend_from_slice(&total.to_be_bytes());
        file.resize(48, 0);
        file.extend_from_slice(entries);
        file
    }

    #[test]
    fn a_woff2_file_declares_its_header_its_tables_and_its_stream() {
        // `cmap` (index 0, version 0, untransformed) of 1000 bytes, and
        // `glyf` (index 10, version 0, transformed) of 2^30 bytes from a
        // stream of 300.
        let entries = [
            0x00, 0x87, 0x68, 0x0a, 0x84, 0x80, 0x80, 0x80, 0x00, 0x82, 0x2c,
        ];
        assert_eq!(
            declared_sfnt_size(&woff2(&[0, 1, 0, 0], 2, 100, &entries)),
            Some(12 + 32 + 1000 + (1 << 30))
        );
        // A `glyf` of version 3 is not transformed, so the next byte is the
        // next table's flags.
        let entries = [0xca, 0x87, 0x68, 0x00, 0x10];
        assert_eq!(
            declared_sfnt_size(&woff2(&[0, 1, 0, 0], 2, 0, &entries)),
            Some(12 + 32 + 1000 + 16)
        );
        // Nor are `glyf` and `loca` of version 1, as wuff reads them: the
        // directory of the review's file whose `head` unwraps to 120 MiB,
        // which a check that read a stream length after them missed.
        let entries = [
            0x4a, 0x10, 0x4b, 0x10, 0x01, 0xbc, 0x85, 0x83, 0x09, 0x3f, 0x00, 0x10, 0x41, 0x41,
            0x10,
        ];
        assert_eq!(
            declared_sfnt_size(&woff2(&[0, 1, 0, 0], 4, 1000, &entries)),
            Some(12 + 4 * 16 + 16 + 16 + 125_911_436 + 16)
        );
        // An arbitrary tag, then `hmtx` (index 3) in version 1, transformed,
        // whose stream is longer than its table.
        let entries = [0x3f, b'a', b'b', b'c', b'd', 0x08, 0x43, 0x04, 0x87, 0x68];
        assert_eq!(
            declared_sfnt_size(&woff2(&[0, 1, 0, 0], 2, 0, &entries)),
            Some(8 + 1000)
        );
        // A collection of two faces, of two and one tables of the two:
        // 24 + 2 * 4 for the collection, 12 + 2 * 16 and 12 + 16 for the
        // faces.
        let mut entries = vec![0x00, 0x10, 0x05, 0x10];
        entries.extend_from_slice(&0x0002_0000_u32.to_be_bytes());
        entries.push(2);
        entries.extend_from_slice(&[2, 0, 1, 0, 0, 0, 1]);
        entries.extend_from_slice(&[1, 0, 1, 0, 0, 1]);
        assert_eq!(
            declared_sfnt_size(&woff2(b"ttcf", 2, 0, &entries)),
            Some(24 + 8 + 44 + 28 + 32)
        );
        // A leading zero byte, a value past 32 bits, and a directory cut
        // short are unreadable.
        for entries in [
            &[0x00, 0x80, 0x01][..],
            &[0x00, 0x90, 0x80, 0x80, 0x80, 0x00][..],
            &[0x00, 0x87][..],
        ] {
            assert_eq!(
                declared_sfnt_size(&woff2(&[0, 1, 0, 0], 1, 0, entries)),
                None
            );
        }
    }
}
