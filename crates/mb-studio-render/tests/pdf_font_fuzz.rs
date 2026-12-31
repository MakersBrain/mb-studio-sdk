// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-24: the PDF export does not panic on the malformed fonts the
//! backend guards against.
//!
//! The backend sends a face krilla's font reader would panic on to outlines
//! before krilla sees it, as it does a face with malformed colour bitmap
//! strike sizes, and shows a glyph past a face's glyphs as glyph 0. It does
//! not guard against every panic of krilla: some malformed CFF and CFF2
//! tables still stop its subsetter, and colour bitmap tables malformed
//! otherwise may stop krilla itself. This test's faces have neither, and
//! story E4-28 is to recover from them. This test holds the rest.
//!
//! The test changes faces at random, from a fixed seed, in memory: DejaVu
//! Sans Book and its copy with only the space, `a` to `z`, U+002D and U+00AD,
//! from `fixtures/layout/fonts/`. In one or two of a face's tables it flips
//! bits, writes random bytes, shortens the table or moves it in the table
//! directory, writes a 16-bit value at either end of its range, or writes a
//! 32-bit value past the table's length where an offset or a length may be.
//! Each changed face is the font of a document of two pages, text at half
//! opacity on the first and text turned by 30 degrees on the second, each
//! drawing letters the other does not, which is laid out, built into
//! scenes, and written as a PDF by `write_pdf` and by a `PdfWriter` given
//! the pages one at a time. The export may refuse the face, fail with an
//! error, or draw the face as outlines or as text; it must not panic. A
//! panic fails the test with its try and where it panicked, which the seed
//! and the try reproduce: no changed face is written or committed.
//!
//! `MB_STUDIO_FONT_FUZZ_TRIES` sets how many faces are tried, 3000 by
//! default, `MB_STUDIO_FONT_FUZZ_SEED` the seed, and
//! `MB_STUDIO_FONT_FUZZ_FACES` more faces to change, their paths separated
//! by colons, each tried as often as the two, for longer runs than CI's.
//!
//! The crate archive, which cannot build `pdf` or `text-layout`, leaves this
//! file out.
#![cfg(all(
    feature = "model",
    feature = "v5",
    feature = "pdf",
    feature = "text-layout"
))]

use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Mutex;

use mb_studio_render::backend::pdf::{PdfOptions, PdfSources, PdfWriter, write_pdf};
use mb_studio_render::model::{Container, DocumentLimits, validate_value};
use mb_studio_render::scene::{PageScene, SceneOptions, build_page_by_id};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::json;

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout/fonts");

/// The faces tried by default: some 10 seconds of a debug build.
const TRIES: usize = 3_000;

/// The seed by default.
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Where the last panic was, and its message.
static PANICKED: Mutex<Option<String>> = Mutex::new(None);

/// A xorshift generator: the same seed gives the same changes.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A number below `count`, or 0 when `count` is 0.
    fn below(&mut self, count: usize) -> usize {
        if count == 0 {
            0
        } else {
            usize::try_from(self.next() % count as u64).unwrap()
        }
    }

    fn byte(&mut self) -> u8 {
        self.next().to_be_bytes()[7]
    }
}

/// The `u32` at `at`, if `bytes` holds one there.
fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let word: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    usize::try_from(u32::from_be_bytes(word)).ok()
}

/// The table records of `sfnt`: where each record is, and its table's
/// offset and length.
fn tables(sfnt: &[u8]) -> Vec<(usize, usize, usize)> {
    let count = usize::from(u16::from_be_bytes([sfnt[4], sfnt[5]]));
    (0..count)
        .map(|index| 12 + 16 * index)
        .filter_map(|record| {
            Some((
                record,
                u32_at(sfnt, record + 8)?,
                u32_at(sfnt, record + 12)?,
            ))
        })
        .filter(|&(_, offset, length)| length > 0 && offset + length <= sfnt.len())
        .collect()
}

/// `sfnt` changed in one or two of its tables.
fn changed(sfnt: &[u8], random: &mut Random) -> Vec<u8> {
    let mut bytes = sfnt.to_vec();
    let tables = tables(sfnt);
    for _ in 0..1 + random.below(2) {
        let (record, offset, length) = tables[random.below(tables.len())];
        match random.below(7) {
            0 => {
                for _ in 0..1 + random.below(4) {
                    let at = offset + random.below(length.min(64));
                    bytes[at] ^= 1 << random.below(8);
                }
            }
            1 => {
                for _ in 0..1 + random.below(8) {
                    let at = offset + random.below(length);
                    bytes[at] = random.byte();
                }
            }
            2 => {
                let shorter = u32::try_from(random.below(length)).unwrap();
                bytes[record + 12..record + 16].copy_from_slice(&shorter.to_be_bytes());
            }
            3 | 4 => {
                // Within the first 256 bytes, or anywhere.
                let span = if random.below(2) == 0 {
                    length.min(256)
                } else {
                    length
                };
                let at = offset + 2 * random.below(span / 2);
                let value: u16 = [0, 1, 2, 0x7FFF, 0x8000, 0xFFFF][random.below(6)];
                if at + 2 <= offset + length {
                    bytes[at..at + 2].copy_from_slice(&value.to_be_bytes());
                }
            }
            5 => {
                let moved = u32::try_from(random.below(sfnt.len() + 64)).unwrap();
                bytes[record + 8..record + 12].copy_from_slice(&moved.to_be_bytes());
            }
            _ => {
                let at = offset + 2 * random.below(length.min(64) / 2);
                let past = u32::try_from(length + random.below(1 << 16)).unwrap();
                if at + 4 <= offset + length {
                    bytes[at..at + 4].copy_from_slice(&past.to_be_bytes());
                }
            }
        }
    }
    bytes
}

/// What became of a changed face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    /// The store, the document or the scene refused it.
    Refused,
    /// `write_pdf` failed.
    Failed,
    /// `write_pdf` drew it as outlines.
    Outlines,
    /// `write_pdf` drew it as text.
    Text,
}

/// Exports a document of two pages of text in the face `sfnt`, through
/// `write_pdf` and through a `PdfWriter`, whatever the writer returns.
fn export(sfnt: &[u8]) -> Outcome {
    let sha256 = sha256_hex(sfnt);
    let mut store = ResourceStore::new();
    if store.put(&sha256, "font/ttf", sfnt.to_vec()).is_err() {
        return Outcome::Refused;
    }
    let value = json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-font-fuzz",
        "title": "A changed face (story E4-24)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": [
            {"id": "p", "size": {"width": 100000, "height": 40000}, "elements": [
                {"id": "a", "type": "text", "story": "s-a", "overflow": "word-wrap",
                 "opacity": 500,
                 "transform": {"x": 5000, "y": 5000, "width": 90000, "height": 30000}}]},
            {"id": "q", "size": {"width": 100000, "height": 40000}, "elements": [
                {"id": "b", "type": "text", "story": "s-b", "overflow": "no-wrap",
                 "transform": {"x": 10000, "y": 10000, "width": 80000, "height": 10000,
                               "rotation": 30000}}]},
        ],
        "stories": [
            {"id": "s-a", "defaults": {"font": "f", "size": 5000},
             "text": "Hello office waffle, a WAVE of fine text\tto\u{ad}day."},
            {"id": "s-b", "defaults": {"font": "f", "size": 5000},
             "text": "zebra quay jump - xylophone \u{152}uvre"},
        ],
        "fonts": [{"id": "f", "family": "Changed", "weight": 400, "style": "normal",
                   "source": {"resource": sha256}}],
        "resources": [{"sha256": sha256, "name": "changed.ttf", "mediaType": "font/ttf",
                       "byteLength": sfnt.len()}],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    });
    let Ok(document) = validate_value(value, Container::Package, &DocumentLimits::default()) else {
        return Outcome::Refused;
    };
    let options = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    let Ok(scenes) = document
        .pages
        .iter()
        .map(|page| build_page_by_id(&document, page.id.as_str(), "o", &options))
        .collect::<Result<Vec<PageScene>, _>>()
    else {
        return Outcome::Refused;
    };
    let mut sources = PdfSources::new(&document);
    sources.store = Some(&store);
    let mut writer = PdfWriter::new(&PdfOptions::default());
    if scenes
        .iter()
        .all(|scene| writer.add_page(scene, &sources).is_ok())
    {
        let _ = writer.finish();
    }
    match write_pdf(&scenes, &sources, &PdfOptions::default()) {
        Err(_) => Outcome::Failed,
        Ok(file) if file.notices.is_empty() => Outcome::Text,
        Ok(_) => Outcome::Outlines,
    }
}

/// The number the environment variable `name` gives, else `default`.
fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |value| {
        let value = value.trim();
        value
            .strip_prefix("0x")
            .map_or_else(|| value.parse(), |hex| u64::from_str_radix(hex, 16))
            .unwrap_or_else(|_| panic!("{name}: {value}"))
    })
}

/// No changed face panics the PDF export.
#[test]
fn no_changed_face_panics_the_pdf_export() {
    let tries = usize::try_from(setting("MB_STUDIO_FONT_FUZZ_TRIES", TRIES as u64)).unwrap();
    let seed = setting("MB_STUDIO_FONT_FUZZ_SEED", SEED);
    let mut faces = vec![
        fs::read(format!("{FONTS}/dejavu-sans-no-u2010.ttf")).unwrap(),
        fs::read(format!("{FONTS}/dejavu-sans-400.ttf")).unwrap(),
    ];
    // Untouched, each face is drawn as text.
    for sfnt in &faces {
        assert_eq!(export(sfnt), Outcome::Text);
    }
    let more = std::env::var("MB_STUDIO_FONT_FUZZ_FACES").unwrap_or_default();
    for path in more.split(':').filter(|path| !path.is_empty()) {
        faces.push(fs::read(path).unwrap_or_else(|error| panic!("{path}: {error}")));
    }
    let shown = panic::take_hook();
    panic::set_hook(Box::new(|info| {
        let place = info
            .location()
            .map(|location| {
                let mut file = location.file().to_owned();
                while file.contains("//") {
                    file = file.replace("//", "/");
                }
                format!("{file}:{}", location.line())
            })
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|message| (*message).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        if let Ok(mut panicked) = PANICKED.lock() {
            *panicked = Some(format!("{place}: {message}"));
        }
    }));
    let mut random = Random(seed.max(1));
    let mut panics = Vec::new();
    let mut outcomes = std::collections::BTreeMap::new();
    for attempt in 0..tries {
        // The small face three times in four, as it lays out faster, or
        // each face in turn.
        let sfnt = if faces.len() == 2 {
            &faces[usize::from(attempt % 4 == 3)]
        } else {
            &faces[attempt % faces.len()]
        };
        let changed = changed(sfnt, &mut random);
        match panic::catch_unwind(AssertUnwindSafe(|| export(&changed))) {
            Ok(outcome) => *outcomes.entry(outcome).or_insert(0) += 1,
            Err(_) => {
                let place = PANICKED.lock().unwrap().take().unwrap_or_default();
                panics.push(format!("try {attempt}: {place}"));
            }
        }
    }
    panic::set_hook(shown);
    println!("seed {seed:#x}, {tries} tries: {outcomes:?}");
    assert!(
        panics.is_empty(),
        "seed {seed:#x}, {} of {tries} tries panicked:\n{}",
        panics.len(),
        panics.join("\n")
    );
    // The changes reach krilla: some faces are drawn as text, and some as
    // outlines.
    if tries >= TRIES {
        assert!(outcomes.contains_key(&Outcome::Text), "{outcomes:?}");
        assert!(outcomes.contains_key(&Outcome::Outlines), "{outcomes:?}");
    }
}
