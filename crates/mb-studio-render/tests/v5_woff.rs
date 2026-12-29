// SPDX-License-Identifier: AGPL-3.0-or-later
//! WOFF and WOFF2 faces whose headers claim more than v5's decoded-resource
//! budget. wuff sizes its buffers by a file's headers, so v5's renderer reads
//! them first (`crate::woff::declared_sfnt_size`) and refuses such a face
//! before it is decompressed, without reserving what it claims: the files of
//! the E4-09 review, whose text layout checks the same headers
//! (`tests/layout.rs`). The faces are built here, so the crate archive keeps
//! the test; `tests/v5_render.rs` renders the fixtures' real web faces.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use mb_studio_render::v5::{
    Document,
    render::{self, RenderError},
};
use sha2::{Digest, Sha256};

/// The smallest block the allocator counts as large: twice what a face may
/// unwrap to by default (`ProcessingLimits::max_decoded_resource_bytes`), and
/// far more than a render of these documents allocates otherwise.
const LARGE: usize = 16 << 20;

thread_local! {
    /// How many large blocks this thread has allocated.
    static LARGE_BLOCKS: Cell<usize> = const { Cell::new(0) };
}

/// How many large blocks this thread has allocated. Each test runs on a
/// thread of its own, so a test counts its own blocks alone, whatever the
/// others allocate meanwhile.
fn large_blocks() -> usize {
    LARGE_BLOCKS.with(Cell::get)
}

/// Counts each thread's large blocks, so that the tests see whether the
/// renderer reserved what a file claims.
struct Counting;

// SAFETY: every call is passed on to `System` unchanged. The counter is a
// thread-local `Cell` with a constant initialiser and no destructor, which
// allocates and registers nothing, and `try_with` skips it while the thread
// is torn down. `alloc_zeroed` and `realloc` keep their default bodies,
// which go through `alloc` and `dealloc`.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= LARGE {
            let _ = LARGE_BLOCKS.try_with(|count| count.set(count.get() + 1));
        }
        // SAFETY: the caller's contract for `alloc`, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract for `dealloc`, passed on.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// A label whose one text element is set in the face `font`, of the media
/// type `media_type`.
fn document(font: &[u8], media_type: &str) -> Document {
    let sha256 = format!("{:x}", Sha256::digest(font));
    let data = STANDARD.encode(font);
    Document::from_json(&format!(
        r#"{{"version":4,"name":"web face","media":{{"width":50000,"height":30000,"unit":"micrometre","dpi":203,"orientation":"landscape","printableBounds":{{"x":0,"y":0,"width":50000,"height":30000}},"shape":"rectangle"}},"coordinateSystem":{{"unit":"micrometre","origin":"top-left","rounding":"half-away-from-zero"}},"elements":[{{"type":"text","id":"text","transform":{{"x":3000,"y":3000,"width":18000,"height":6000}},"zOrder":0,"text":"abc","fontResource":"face","fontSize":3000,"horizontalAlign":"left","verticalAlign":"top","overflow":"clip"}}],"resources":[{{"id":"face","mediaType":"{media_type}","sha256":"{sha256}","dataBase64":"{data}"}}],"fields":[],"extensions":{{}}}}"#
    ))
    .expect("a document")
}

/// Renders `font` twice and checks that neither render allocated a large
/// block, and that each refused the face as too large.
fn refused_as_too_large(font: &[u8], media_type: &str) {
    let document = document(font, media_type);
    let large = large_blocks();
    let results = [(); 2].map(|()| render::render(&document, Default::default()));
    assert_eq!(large_blocks(), large, "a large block was allocated");
    for result in results {
        match result {
            Err(RenderError::Font(message)) => assert_eq!(message, "decoded face is too large"),
            other => panic!("{other:?}"),
        }
    }
}

/// A WOFF 1.0 file of one table, `orig_length` bytes once inflated from
/// `data`, with an honest `totalSfntSize`.
fn woff1(orig_length: u32, data: &[u8]) -> Vec<u8> {
    let total = 12 + 16 + orig_length.next_multiple_of(4);
    let mut file = Vec::new();
    file.extend_from_slice(b"wOFF");
    file.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    file.extend_from_slice(&(64 + data.len() as u32).next_multiple_of(4).to_be_bytes());
    file.extend_from_slice(&1_u16.to_be_bytes());
    file.extend_from_slice(&0_u16.to_be_bytes());
    file.extend_from_slice(&total.to_be_bytes());
    file.extend_from_slice(&1_u16.to_be_bytes());
    file.resize(44, 0);
    file.extend_from_slice(b"zzzz");
    file.extend_from_slice(&64_u32.to_be_bytes());
    file.extend_from_slice(&(data.len() as u32).to_be_bytes());
    file.extend_from_slice(&orig_length.to_be_bytes());
    file.extend_from_slice(&0_u32.to_be_bytes());
    file.extend_from_slice(data);
    file.resize(file.len().next_multiple_of(4), 0);
    file
}

/// A zlib stream that inflates to `1 + 258 * copies` zero bytes: one
/// fixed-Huffman block of a literal zero, then `copies` copies of the 258
/// bytes before it at distance 1, 13 bits each.
fn zeros_zlib(copies: usize) -> Vec<u8> {
    struct Bits {
        out: Vec<u8>,
        held: u64,
        count: u32,
    }
    impl Bits {
        /// Deflate packs fields from the least significant bit.
        fn put(&mut self, value: u32, bits: u32) {
            self.held |= u64::from(value) << self.count;
            self.count += bits;
            while self.count >= 8 {
                self.out.push(self.held as u8);
                self.held >>= 8;
                self.count -= 8;
            }
        }
    }
    // A Huffman code goes in from its most significant bit.
    let code = |value: u32, bits: u32| value.reverse_bits() >> (32 - bits);
    let mut bits = Bits {
        out: vec![0x78, 0x01],
        held: 0,
        count: 0,
    };
    // The last block, of fixed codes.
    bits.put(1, 1);
    bits.put(1, 2);
    // Literal 0, then length 258 (symbol 285) at distance 1 (code 0).
    bits.put(code(0x30, 8), 8);
    let copy = code(0xc5, 8) | (code(0, 5) << 8);
    for _ in 0..copies {
        bits.put(copy, 13);
    }
    // End of block (symbol 256).
    bits.put(code(0, 7), 7);
    bits.put(0, 7);
    let mut out = bits.out;
    // Adler-32 of zeros: 1, and the length.
    let length = 1 + 258 * copies as u64;
    out.extend_from_slice(&((((length % 65_521) as u32) << 16) | 1).to_be_bytes());
    out
}

/// The 76-byte WOFF file of the E4-09 review, which claims a table of
/// 3.75 GiB, made wuff reserve it.
#[test]
fn a_woff_face_of_76_bytes_that_claims_4_gib_is_refused() {
    let claims = woff1(
        0xf000_0000,
        &[
            0x78, 0x9c, 0x63, 0x60, 0x40, 0x05, 0x00, 0x00, 0x10, 0x00, 0x01,
        ],
    );
    assert_eq!(claims.len(), 76);
    refused_as_too_large(&claims, "font/woff");
}

/// A WOFF file of 423 KB whose table really inflates to 64 MiB, which wuff
/// filled.
#[test]
fn a_woff_face_that_inflates_to_64_mib_is_refused() {
    let copies = 260_111;
    let bomb = woff1(1 + 258 * copies as u32, &zeros_zlib(copies));
    assert_eq!(bomb.len(), 422_756);
    refused_as_too_large(&bomb, "font/woff");
}

/// A WOFF2 header up to its version, of a file of `length` bytes and
/// `tables` tables, which claims an sfnt of `total` bytes from a stream of
/// `compressed` bytes.
fn woff2_header(length: u32, tables: u16, total: u32, compressed: u32) -> Vec<u8> {
    let mut file = Vec::new();
    file.extend_from_slice(b"wOF2");
    file.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    file.extend_from_slice(&length.to_be_bytes());
    file.extend_from_slice(&tables.to_be_bytes());
    file.extend_from_slice(&0_u16.to_be_bytes());
    file.extend_from_slice(&total.to_be_bytes());
    file.extend_from_slice(&compressed.to_be_bytes());
    // Version 1.0.
    file.extend_from_slice(&1_u16.to_be_bytes());
    file.extend_from_slice(&0_u16.to_be_bytes());
    file
}

/// A WOFF2 directory whose `cmap` claims 1 GiB. wuff refuses it too, past
/// its own cap of 128 MiB, as unreadable; the renderer refuses it by its
/// headers, as too large.
#[test]
fn a_woff2_directory_that_claims_1_gib_is_refused() {
    let mut file = woff2_header(0, 1, 0, 0);
    file.resize(48, 0);
    file.extend_from_slice(&[0x00, 0x84, 0x80, 0x80, 0x80, 0x00]);
    refused_as_too_large(&file, "font/woff2");
}

/// The E4-09 review's WOFF2 file whose `glyf` and `loca` carry transform
/// version 1, which wuff reads as untransformed: read otherwise, the rest of
/// the directory falls out of step, and its `head` of 120 MiB goes unseen.
/// Its stream is 102 bytes of brotli that inflate to the 120 MiB of zeros
/// the directory describes, and a private block brings the file to the
/// compression ratio wuff accepts, so wuff decompressed all of it.
#[test]
fn a_woff2_face_whose_glyf_is_version_1_is_refused() {
    // glyf version 1 of 16 bytes, loca version 1 of 16, head of 125,911,433
    // and a table tagged 0x00104141 of 16.
    let directory = [
        0x4a, 0x10, 0x4b, 0x10, 0x01, 0xbc, 0x85, 0x83, 0x09, 0x3f, 0x00, 0x10, 0x41, 0x41, 0x10,
    ];
    let zeros: usize = 16 + 16 + 125_911_433 + 16;
    let stream = [
        0xcf, 0xff, 0xff, 0x7f, 0x00, 0x24, 0x00, 0xe2, 0xb1, 0x40, 0x72, 0xef, 0xff, 0xf9, 0xff,
        0xff, 0x0f, 0x80, 0x04, 0x40, 0x1c, 0x16, 0x80, 0xee, 0xfd, 0x3f, 0xff, 0xff, 0xff, 0x01,
        0x90, 0x00, 0x88, 0xc3, 0x02, 0xd0, 0xbd, 0xff, 0xe7, 0xff, 0xff, 0x3f, 0x00, 0x12, 0x00,
        0x71, 0x58, 0x00, 0xba, 0xf7, 0xff, 0xfc, 0xff, 0xff, 0x07, 0x40, 0x02, 0x20, 0x0e, 0x0b,
        0x40, 0xf7, 0xfe, 0x9f, 0xff, 0xff, 0xff, 0x00, 0x48, 0x00, 0xc4, 0x61, 0x01, 0xe8, 0xde,
        0xff, 0xf3, 0xff, 0xff, 0x1f, 0x00, 0x09, 0x80, 0x38, 0x2c, 0x00, 0xdd, 0xfb, 0xff, 0xc4,
        0x0d, 0x0a, 0x04, 0x20, 0x01, 0x10, 0x87, 0x05, 0x30, 0x97, 0x13, 0x08,
    ];
    let private_at = (48 + directory.len() + stream.len()).next_multiple_of(4);
    let private_length = zeros / 90 + 4096;
    let length = private_at + private_length;
    let mut file = woff2_header(length as u32, 4, 1000, stream.len() as u32);
    // No metadata block, then the private block.
    file.extend_from_slice(&[0; 12]);
    file.extend_from_slice(&(private_at as u32).to_be_bytes());
    file.extend_from_slice(&(private_length as u32).to_be_bytes());
    file.extend_from_slice(&directory);
    file.extend_from_slice(&stream);
    file.resize(length, 0);
    assert_eq!(file.len(), 1_403_280);
    refused_as_too_large(&file, "font/woff2");
}
