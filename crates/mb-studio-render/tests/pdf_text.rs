// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-24: the PDF backend writes glyph runs as text in subset fonts,
//! or as outlines where a font's licence forbids embedding it.
//!
//! - Text draws where its outlines draw. The nine frames along paths of
//!   `fixtures/scene/text-path/` (story E4-13), text along a straight path
//!   that rises by 30 degrees, its last words italic in an upright face,
//!   and two pages of runs in red, italic in an upright face, underlined,
//!   with a tab and ligatures, in a frame turned by 30 degrees and in two
//!   lines, are each written once in DejaVu Sans as it is, as text, and once
//!   in copies of it whose `fsType` is 2, as the outlines E4-23 drew.
//!   poppler renders both alike, within [`Apart::alike`], at 300 and 600
//!   dpi. The first page of runs with each glyph moved by 0.1 mm, or with
//!   the italic run drawn upright, is not alike, so the comparison sees what
//!   it is for.
//! - So does text that a transparency group or a soft mask draws, which
//!   clips it to the box krilla gives its text object: text at half opacity
//!   in a frame of auto height and in one of fixed height, its last glyphs
//!   italic, text in a group at half opacity, and text clipped by a union of
//!   two rectangles, which is a soft mask. The first and third end in a
//!   run of two U+0416, whose glyph reaches past 1 em right of its origin,
//!   so that the second reaches past the box krilla would give the run
//!   were the face's reach 1 em.
//! - Each PDF of text lists one embedded subset font with its `ToUnicode`
//!   map for each face (`pdffonts`), and its text (`pdftotext -raw`) is the
//!   text its glyph runs carry, word for word, or, on a page with text that
//!   is not upright, letter for letter (`support/drawn_text.rs`); each PDF of outlines lists no font
//!   and holds no text, and the backend returns the notice
//!   `export.font_outlined` for DejaVu Sans, once.
//! - A glyph's text is the text it draws. In the font's `ToUnicode` map a
//!   glyph before a tab, which the scene gives the tab's text too, maps to
//!   its own letter, and the PDF writes no `/ActualText` for the same glyph
//!   later; a soft hyphen where a line breaks maps to U+00AD where it draws
//!   U+2010, and, in a face without U+2010, where it draws U+002D's glyph,
//!   to "-", which the text's own hyphens later draw too.
//! - Spike S4's rule, X5: fonts whose `fsType` is 0, 4 or 8 are embedded,
//!   and fonts whose `fsType` is 2, 0x0102 or 0x0200 are drawn as outlines
//!   with the notice. A document of all six over two pages lists three fonts
//!   and returns the notices of the other three families in the order its
//!   pages first draw them, each family once, two faces of one of them
//!   included. Two families of one restricted face each get the notice.
//! - A frame that mixes the bitmap face with an outline face (story E4-51)
//!   draws its outline runs as text in the subset font, whose `ToUnicode`
//!   map holds their characters alone, and its runs in the bitmap face as
//!   dots, which give no text (decision 24).
//! - A face whose licence lets a PDF embed it but which krilla cannot read
//!   as the layout does, or cannot subset, is drawn as outlines with the
//!   notice `export.font_unembeddable`, and the PDF is written: faces with
//!   malformed `post`, `head`, `hhea`, `cmap`, `name` and `fvar` tables and
//!   table directories. A face just inside each limit is text.
//! - A face krilla cannot subset with a glyph that only a second page
//!   draws, which the trial of the first page does not see, is drawn as
//!   outlines with the notice: `write_pdf` writes the document again. A
//!   `PdfWriter` given the pages one at a time refuses that document with
//!   `pdf.write`. A glyph past the face's glyphs that only a second page
//!   draws is shown as glyph 0, and the face stays text.
//!
//! The test fonts are DejaVu Sans Book and Bold from `fixtures/layout/fonts/`,
//! and the Book face with only the space, `a` to `z`, U+002D and U+00AD
//! (`dejavu-sans-no-u2010.ttf`), with tables changed, replaced or added in
//! memory, and the table's checksum and the font's checksum adjustment
//! written again ([`patched`], [`with_table`], [`with_new_table`]); no
//! changed font is committed. DejaVu's licence, which `NOTICE.md` gives,
//! lets the fonts be changed under names without "Bitstream", "Vera",
//! "Tavmjong Bah" or "Arev"; the copies keep DejaVu's names, or, with a
//! `name` table replaced, none.
//!
//! The PDF tools come from `PATH` (`tests/pdf_support`). The crate archive,
//! which cannot build `pdf` or `text-layout`, leaves this file out.
#![cfg(all(
    feature = "model",
    feature = "v5",
    feature = "pdf",
    feature = "text-layout"
))]

#[path = "support/drawn_text.rs"]
mod drawn_text;
#[allow(dead_code)]
mod pdf_support;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use mb_studio_render::backend::pdf::{
    PdfErrorCode, PdfFile, PdfNotice, PdfOptions, PdfSources, PdfWriter, write_pdf,
};
use mb_studio_render::font_embedding::FontEmbedding;
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{
    Clip, GlyphOutlines, GlyphRun, Group, Item, PageScene, Rect, SceneOptions, build_page_by_id,
};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::{Value, json};

use drawn_text::{drawn_text, glyph_runs, unspaced, words};
use pdf_support::{PdfTools, Rgb, Tool};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout/fonts");
const TEXT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/scene/text-path");

/// DejaVu Sans Book and Bold.
const FACES: [&str; 2] = ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"];

/// The resolution of the renders of the pages of runs compared.
const RUNS_DPI: u32 = 600;

/// The bytes of a face of `fixtures/layout/fonts/`.
fn face(file: &str) -> Vec<u8> {
    fs::read(format!("{FONTS}/{file}")).expect("a face")
}

/// The big-endian `u32` at `at`.
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// The OpenType checksum of `bytes`: the sum of its big-endian `u32`s, the
/// last padded with zeros.
fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0_u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// The bytes of `sfnt`'s table `tag`.
fn table<'a>(sfnt: &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
    let tables = usize::from(u16::from_be_bytes([sfnt[4], sfnt[5]]));
    let record = (0..tables)
        .map(|index| 12 + 16 * index)
        .find(|&record| &sfnt[record..record + 4] == tag)
        .expect("the table");
    let offset = u32_at(sfnt, record + 8) as usize;
    &sfnt[offset..offset + u32_at(sfnt, record + 12) as usize]
}

/// `sfnt` with `new` written at `at` in its table `tag`, the table's
/// checksum and the `head` table's checksum adjustment written again, as
/// the OpenType specification computes them.
fn patched(sfnt: &[u8], tag: &[u8; 4], at: usize, new: &[u8]) -> Vec<u8> {
    let mut bytes = sfnt.to_vec();
    let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let record = |tag: &[u8; 4]| {
        (0..tables)
            .map(|index| 12 + 16 * index)
            .find(|&record| &bytes[record..record + 4] == tag)
            .unwrap_or_else(|| panic!("no {} table", String::from_utf8_lossy(tag)))
    };
    let (changed, head) = (record(tag), record(b"head"));
    let place = |record: usize| {
        (
            u32_at(&bytes, record + 8) as usize,
            u32_at(&bytes, record + 12) as usize,
        )
    };
    let (offset, length) = place(changed);
    let (head_offset, _) = place(head);
    bytes[offset + at..offset + at + new.len()].copy_from_slice(new);
    let table = checksum(&bytes[offset..offset + length]);
    bytes[changed + 4..changed + 8].copy_from_slice(&table.to_be_bytes());
    bytes[head_offset + 8..head_offset + 12].fill(0);
    let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&bytes));
    bytes[head_offset + 8..head_offset + 12].copy_from_slice(&adjustment.to_be_bytes());
    bytes
}

/// `sfnt` with its table `tag` replaced by `table`, which is added at its
/// end, the table's record and the `head` table's checksum adjustment
/// written again; the old table stays, unused.
fn with_table(sfnt: &[u8], tag: &[u8; 4], table: &[u8]) -> Vec<u8> {
    let mut bytes = sfnt.to_vec();
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    let offset = u32::try_from(bytes.len()).unwrap();
    bytes.extend_from_slice(table);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let record = (0..tables)
        .map(|index| 12 + 16 * index)
        .find(|&record| &bytes[record..record + 4] == tag)
        .expect("the table");
    bytes[record + 4..record + 8].copy_from_slice(&checksum(table).to_be_bytes());
    bytes[record + 8..record + 12].copy_from_slice(&offset.to_be_bytes());
    let length = u32::try_from(table.len()).unwrap();
    bytes[record + 12..record + 16].copy_from_slice(&length.to_be_bytes());
    // `patched` writes the checksum adjustment again.
    patched(&bytes, tag, 0, &table[..4])
}

/// `sfnt` with the `fsType` of its OS/2 table set to `fs_type`.
fn with_fs_type(sfnt: &[u8], fs_type: u16) -> Vec<u8> {
    let bytes = patched(sfnt, b"OS/2", 8, &fs_type.to_be_bytes());
    assert_eq!(FontEmbedding::of(&bytes).fs_type(), fs_type);
    bytes
}

/// A package's document, validated.
fn package(value: Value) -> StudioDocument {
    validate_value(value, Container::Package, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// A store holding `faces`, and their SHA-256s.
fn store_of(faces: &[Vec<u8>]) -> (ResourceStore, Vec<String>) {
    let mut store = ResourceStore::new();
    let hashes = faces
        .iter()
        .map(|bytes| {
            let sha256 = sha256_hex(bytes);
            store
                .put(&sha256, "font/ttf", bytes.clone())
                .expect("the store takes the face");
            sha256
        })
        .collect();
    (store, hashes)
}

/// The scene of every page of `document` through the output `output`, its
/// faces from `store`.
fn scenes(document: &StudioDocument, store: &ResourceStore, output: &str) -> Vec<PageScene> {
    let options = SceneOptions {
        store: Some(store),
        ..SceneOptions::default()
    };
    document
        .pages
        .iter()
        .map(|page| {
            build_page_by_id(document, page.id.as_str(), output, &options)
                .unwrap_or_else(|error| panic!("{error}"))
        })
        .collect()
}

/// The PDF of `scenes`, their faces from `document` and `store`.
fn pdf(scenes: &[PageScene], document: &StudioDocument, store: &ResourceStore) -> PdfFile {
    let mut sources = PdfSources::new(document);
    sources.store = Some(store);
    write_pdf(scenes, &sources, &PdfOptions::default()).unwrap_or_else(|error| panic!("{error}"))
}

/// Writes `bytes` to `name` in `folder`.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// The notice of text in `family` drawn as outlines.
fn outlined(family: &str) -> PdfNotice {
    PdfNotice::FontOutlined {
        font: family.to_owned(),
    }
}

/// How far apart two renders of one page are.
///
/// Text and its outlines are filled by two rasterisers in poppler, its
/// font renderer and its path filler, which agree inside a glyph but not
/// along its edges: the font renderer puts a glyph's origin on a whole
/// pixel down the page, and on a quarter pixel across it. So both renders
/// are summed over 3 by 3 pixels, the page's white beyond its edges, and
/// each pixel held to the nearest of the other's 3 by 3 pixels about it,
/// both ways, in the channel where they differ most.
#[derive(Debug)]
struct Apart {
    /// The largest difference, in levels of one pixel (a ninth of the sum),
    /// and where.
    most: (f64, (u32, u32)),
    /// The share of the page where the difference is over 32 levels.
    share: f64,
}

impl Apart {
    /// The comparison of two renders of the same size.
    fn of(a: &Rgb, b: &Rgb) -> Apart {
        assert_eq!((a.width, a.height), (b.width, b.height));
        let (width, height) = (a.width as usize, a.height as usize);
        let sum = |render: &Rgb| -> Vec<[u16; 3]> {
            let pixel = |x: isize, y: isize| -> [u8; 3] {
                if x < 0 || y < 0 || x >= width as isize || y >= height as isize {
                    [255; 3]
                } else {
                    render.at(x as u32, y as u32)
                }
            };
            let mut sums = vec![[0_u16; 3]; width * height];
            for y in 0..height as isize {
                for x in 0..width as isize {
                    let mut total = [0_u16; 3];
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let [r, g, b] = pixel(x + dx, y + dy);
                            total[0] += u16::from(r);
                            total[1] += u16::from(g);
                            total[2] += u16::from(b);
                        }
                    }
                    sums[y as usize * width + x as usize] = total;
                }
            }
            sums
        };
        let sums = [sum(a), sum(b)];
        let difference = |p: [u16; 3], q: [u16; 3]| {
            (0..3)
                .map(|channel| p[channel].abs_diff(q[channel]))
                .max()
                .unwrap()
        };
        let nearest = |from: &[[u16; 3]], to: &[[u16; 3]], x: usize, y: usize| {
            let mut least = u16::MAX;
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    least = least.min(difference(from[y * width + x], to[ny * width + nx]));
                }
            }
            least
        };
        let mut most = (0, (0, 0));
        let mut over = 0_u32;
        for y in 0..height {
            for x in 0..width {
                let at = y * width + x;
                if sums[0][at] == sums[1][at] {
                    continue;
                }
                let apart =
                    nearest(&sums[0], &sums[1], x, y).max(nearest(&sums[1], &sums[0], x, y));
                if apart > most.0 {
                    most = (apart, (x as u32, y as u32));
                }
                if apart > 9 * 32 {
                    over += 1;
                }
            }
        }
        Apart {
            most: (f64::from(most.0) / 9.0, most.1),
            share: f64::from(over) / (width * height) as f64,
        }
    }

    /// Whether the renders are alike: within 64 levels everywhere, and
    /// over 32 on at most 0.25 % of the page. Text and its outlines differ
    /// by at most 45 levels and over 32 on at most 0.07 % of the page with
    /// poppler 26.06; the runs page moved by 0.1 mm differs by 130 and on
    /// 0.5 %.
    fn alike(&self) -> bool {
        self.most.0 <= 64.0 && self.share <= 0.0025
    }
}

/// poppler's render of page `page` (from 0) of `pdf` at `dpi`.
fn render(tools: &PdfTools, pdf: &Path, page: usize, dpi: u32) -> Rgb {
    tools.render_rgb(pdf, page as u32 + 1, dpi)
}

/// A document's JSON with each SHA-256 of `from` replaced by the one of
/// `to` at the same index.
fn rehashed(value: &Value, from: &[String], to: &[String]) -> Value {
    let mut text = value.to_string();
    for (from, to) in from.iter().zip(to) {
        text = text.replace(from.as_str(), to);
    }
    serde_json::from_str(&text).unwrap()
}

/// The text-path fixture's document, its faces those of `hashes`.
fn text_path_document(hashes: &[String]) -> Value {
    let text = fs::read_to_string(format!("{TEXT_PATH}/document.json")).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    let original: Vec<String> = FACES.map(|file| sha256_hex(&face(file))).to_vec();
    rehashed(&value, &original, hashes)
}

/// Two pages of 120 by 80 mm of runs: on the first, red, italic in an
/// upright face, underlined, and in two lines; on the second, with a tab
/// and ligatures, in a frame turned by 30 degrees; its faces those of
/// `hashes`, Book then Bold.
fn runs_document(hashes: &[String]) -> Value {
    let lengths: Vec<usize> = FACES.iter().map(|file| face(file).len()).collect();
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-text",
        "title": "Text in the PDF (story E4-24)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": [
            {"id": "p", "size": {"width": 120000, "height": 80000}, "elements": [
                {"id": "one", "type": "text", "story": "s-runs", "overflow": "no-wrap",
                 "transform": {"x": 5000, "y": 5000, "width": 110000, "height": 10000}},
                {"id": "three", "type": "text", "story": "s-lines", "overflow": "word-wrap",
                 "transform": {"x": 60000, "y": 50000, "width": 50000, "height": 25000}},
            ]},
            {"id": "q", "size": {"width": 120000, "height": 80000}, "elements": [
                {"id": "two", "type": "text", "story": "s-turned", "overflow": "no-wrap",
                 "transform": {"x": 15000, "y": 25000, "width": 70000, "height": 12000,
                               "rotation": 30000}},
            ]},
        ],
        "stories": [
            {"id": "s-runs", "defaults": {"font": "f400", "size": 5000},
             "text": "Up slant face under",
             "runs": [
                {"text": "Up "},
                {"text": "slant ", "italic": true},
                {"text": "face ", "font": "f700"},
                {"text": "under", "underline": true, "color": {"swatch": "sw-red"}},
             ]},
            {"id": "s-turned", "defaults": {"font": "f700", "size": 6000},
             "text": "office\tfluff"},
            {"id": "s-lines", "defaults": {"font": "f400", "size": 4000},
             "text": "Two lines of wrapped text in a frame"},
        ],
        "fonts": [
            {"id": "f400", "family": "DejaVu Sans", "weight": 400, "style": "normal",
             "source": {"resource": hashes[0]}},
            {"id": "f700", "family": "DejaVu Sans", "weight": 700, "style": "normal",
             "source": {"resource": hashes[1]}},
        ],
        "swatches": [{"id": "sw-red", "name": "Red", "color": "#FF0000"}],
        "resources": [
            {"sha256": hashes[0], "name": FACES[0], "mediaType": "font/ttf",
             "byteLength": lengths[0]},
            {"sha256": hashes[1], "name": FACES[1], "mediaType": "font/ttf",
             "byteLength": lengths[1]},
        ],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    })
}

/// A page of 120 by 80 mm of text along a straight path that rises by 30
/// degrees, its last two words italic in the upright face; its faces those
/// of `hashes`, Book then Bold.
fn diagonal_document(hashes: &[String]) -> Value {
    let lengths: Vec<usize> = FACES.iter().map(|file| face(file).len()).collect();
    // tan 30 degrees of 100 mm.
    let box_ = json!({"x": 10000, "y": 10000, "width": 100000, "height": 57735});
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-text-diagonal",
        "title": "Text along a rising path in the PDF (story E4-24)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": [{"id": "p", "size": {"width": 120000, "height": 80000}, "elements": [
            {"id": "line", "type": "path", "transform": box_,
             "commands": [{"kind": "M", "values": [0, 1]}, {"kind": "L", "values": [1, 0]}],
             "stroke": {"paint": {"type": "solid", "color": "#999999"}, "width": 100}},
            {"id": "along", "type": "text", "story": "s", "overflow": "no-wrap",
             "path": {"element": "line", "offset": 0}, "transform": box_},
        ]}],
        "stories": [
            {"id": "s", "defaults": {"font": "f400", "size": 6000},
             "text": "Along a rising slanted line",
             "runs": [{"text": "Along a rising "}, {"text": "slanted line", "italic": true}]},
        ],
        "fonts": [
            {"id": "f400", "family": "DejaVu Sans", "weight": 400, "style": "normal",
             "source": {"resource": hashes[0]}},
            {"id": "f700", "family": "DejaVu Sans", "weight": 700, "style": "normal",
             "source": {"resource": hashes[1]}},
        ],
        "resources": [
            {"sha256": hashes[0], "name": FACES[0], "mediaType": "font/ttf",
             "byteLength": lengths[0]},
            {"sha256": hashes[1], "name": FACES[1], "mediaType": "font/ttf",
             "byteLength": lengths[1]},
        ],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    })
}

/// A page of 160 by 60 mm of four frames of capital Ws, whose glyphs reach
/// past their advance once italic: at half opacity in a frame of auto
/// height, at half opacity in a frame of fixed height with its last glyphs
/// italic, and two opaque frames that [`in_groups`] puts in a group at half
/// opacity and in a soft mask; its faces those of `hashes`, Book then Bold.
fn translucent_document(hashes: &[String]) -> Value {
    let lengths: Vec<usize> = FACES.iter().map(|file| face(file).len()).collect();
    let frame = |id: &str, overflow: &str, opacity: u32, y: u32| {
        json!({"id": id, "type": "text", "story": format!("s-{id}"), "overflow": overflow,
               "opacity": opacity,
               "transform": {"x": 5000, "y": y, "width": 150000, "height": 12000}})
    };
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-text-translucent",
        "title": "Translucent text in the PDF (story E4-24)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": [{"id": "p", "size": {"width": 160000, "height": 60000}, "elements": [
            frame("auto", "auto-height", 500, 2000),
            frame("fixed", "no-wrap", 500, 16000),
            frame("grouped", "no-wrap", 1000, 30000),
            frame("masked", "no-wrap", 1000, 44000),
        ]}],
        "stories": [
            {"id": "s-auto", "defaults": {"font": "f400", "size": 8000},
             "text": "Translucent WW \u{416}\u{416}"},
            {"id": "s-fixed", "defaults": {"font": "f700", "size": 8000},
             "text": "Fixed WWWW",
             "runs": [{"text": "Fixed WW"}, {"text": "WW", "italic": true}]},
            {"id": "s-grouped", "defaults": {"font": "f400", "size": 8000},
             "text": "Grouped WW \u{416}\u{416}"},
            {"id": "s-masked", "defaults": {"font": "f400", "size": 8000},
             "text": "Masked WWW"},
        ],
        "fonts": [
            {"id": "f400", "family": "DejaVu Sans", "weight": 400, "style": "normal",
             "source": {"resource": hashes[0]}},
            {"id": "f700", "family": "DejaVu Sans", "weight": 700, "style": "normal",
             "source": {"resource": hashes[1]}},
        ],
        "resources": [
            {"sha256": hashes[0], "name": FACES[0], "mediaType": "font/ttf",
             "byteLength": lengths[0]},
            {"sha256": hashes[1], "name": FACES[1], "mediaType": "font/ttf",
             "byteLength": lengths[1]},
        ],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    })
}

/// The items of a group inside an element's group: `items`, drawn as one
/// at `opacity`, or clipped to `clip`.
fn inner_group(items: Vec<Item>, opacity: Option<u16>, clip: Option<Clip>) -> Item {
    Item::Group(Group {
        element: None,
        locked: false,
        transform: None,
        clip,
        code: None,
        opacity,
        items,
    })
}

/// `scene`, a scene of [`translucent_document`], with the items of its
/// third element in a group at half opacity, as a placed SVG's group is,
/// and those of its fourth clipped to the union of the page's left and
/// right halves, which keeps the whole page, as a placed SVG's clip path of
/// two shapes is: the PDF backend draws the first in a transparency group
/// and the second in a soft mask.
fn in_groups(scene: &mut PageScene) {
    let (width, height) = (scene.size.width, scene.size.height);
    let half = |x: f64| {
        Clip::Rect(Rect {
            x,
            y: -height,
            width: width / 2.0 + 1_000.0,
            height: 3.0 * height,
        })
    };
    let mut changed = 0;
    for item in &mut scene.items {
        let Item::Group(group) = item else { continue };
        let items = std::mem::take(&mut group.items);
        group.items = match group.element {
            Some(2) => vec![inner_group(items, Some(500), None)],
            Some(3) => {
                let clip = Clip::Union {
                    clips: vec![half(-1_000.0), half(width / 2.0)],
                };
                vec![inner_group(items, None, Some(clip))]
            }
            _ => items,
        };
        changed += usize::from(matches!(group.element, Some(2 | 3)));
    }
    assert_eq!(changed, 2);
}

/// The text each `ToUnicode` map of `pdf` gives each glyph, as
/// `qpdf --qdf` writes the maps uncompressed, the maps of all its fonts
/// together, and how many times the PDF writes `/ActualText`. krilla
/// writes a map as `bfchar` entries alone.
fn to_unicode(tools: &PdfTools, pdf: &Path) -> (Vec<String>, usize) {
    let qdf = tools.run(
        Tool::Qpdf,
        [
            "--qdf".to_owned(),
            "--object-streams=disable".to_owned(),
            pdf.display().to_string(),
            "-".to_owned(),
        ],
    );
    let qdf = String::from_utf8_lossy(&qdf);
    assert!(!qdf.contains("beginbfrange"), "{}", pdf.display());
    let mut texts = Vec::new();
    for block in qdf.split("beginbfchar").skip(1) {
        let block = &block[..block.find("endbfchar").expect("endbfchar")];
        let hex: Vec<&str> = block
            .split('<')
            .skip(1)
            .map(|piece| &piece[..piece.find('>').expect(">")])
            .collect();
        assert_eq!(hex.len() % 2, 0, "{block}");
        for pair in hex.chunks(2) {
            let units: Vec<u16> = (0..pair[1].len())
                .step_by(4)
                .map(|at| u16::from_str_radix(&pair[1][at..at + 4], 16).unwrap())
                .collect();
            texts.push(String::from_utf16(&units).unwrap());
        }
    }
    texts.sort();
    (texts, qdf.matches("/ActualText").count())
}

/// Whether `items` draw text that is not upright: in a turned group, or
/// with turned glyphs.
fn turned(items: &[Item]) -> bool {
    items.iter().any(|item| match item {
        Item::Group(group) => group.transform.is_some() || turned(&group.items),
        Item::GlyphRun(run) => run.glyphs.iter().any(|glyph| glyph.rotation != 0),
        _ => false,
    })
}

/// Every glyph run of `items` changed by `change`.
fn change_runs(items: &mut [Item], change: &impl Fn(&mut GlyphRun)) {
    for item in items {
        match item {
            Item::GlyphRun(run) => change(run),
            Item::Group(group) => change_runs(&mut group.items, change),
            _ => {}
        }
    }
}

/// Acceptance criteria 1 and 2 on text along paths, in colour, italic,
/// underlined and turned: the text draws where E4-23's outlines draw, its
/// fonts are embedded subsets with their text, and the outlines are
/// reported.
#[test]
fn text_draws_where_its_outlines_draw_and_carries_its_text() {
    let test = "text_draws_where_its_outlines_draw_and_carries_its_text";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm, Tool::Pdffonts, Tool::Pdftotext])
    else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let faces: Vec<Vec<u8>> = FACES.iter().map(|file| face(file)).collect();
    let restricted: Vec<Vec<u8>> = faces.iter().map(|bytes| with_fs_type(bytes, 2)).collect();
    let mut all = faces.clone();
    all.extend(restricted);
    let (store, hashes) = store_of(&all);
    let (embedded, outlines) = hashes.split_at(2);
    let mut glyphs = 0;
    let mut upright = 0;
    // The 200 by 200 mm text-path page at 300 dpi, the others at 600: a
    // pixel of 42 µm, so that a glyph 0.1 mm out of place is not alike.
    for (name, output, document, dpi) in [
        (
            "text-path",
            "o-pdf",
            text_path_document as fn(&[String]) -> Value,
            300,
        ),
        ("diagonal", "o", diagonal_document, RUNS_DPI),
        ("runs", "o", runs_document, RUNS_DPI),
    ] {
        let as_text = package(document(embedded));
        let as_outlines = package(document(outlines));
        let text_scenes = scenes(&as_text, &store, output);
        let outline_scenes = scenes(&as_outlines, &store, output);
        let text_pdf = pdf(&text_scenes, &as_text, &store);
        let outline_pdf = pdf(&outline_scenes, &as_outlines, &store);
        assert_eq!(text_pdf.notices, [], "{name}");
        assert_eq!(outline_pdf.notices, [outlined("DejaVu Sans")], "{name}");
        let text_path = write(&folder, &format!("{name}-text.pdf"), &text_pdf.bytes);
        let outline_path = write(&folder, &format!("{name}-outlines.pdf"), &outline_pdf.bytes);

        let faces: BTreeSet<&str> = text_scenes
            .iter()
            .flat_map(|scene| glyph_runs(&scene.items))
            .map(|run| run.font.as_str())
            .collect();
        let fonts = tools.fonts(&text_path);
        assert_eq!(fonts.len(), faces.len(), "{name}: {fonts:?}");
        assert!(
            fonts.iter().all(|font| font.embedded
                && font.subset
                && font.unicode
                && (font.name.ends_with("+DejaVuSans") || font.name.ends_with("+DejaVuSans-Bold"))),
            "{name}: {fonts:?}"
        );
        assert_eq!(tools.fonts(&outline_path), [], "{name}");

        for (page, (text_scene, outline_scene)) in
            text_scenes.iter().zip(&outline_scenes).enumerate()
        {
            let drawn = drawn_text(&text_scene.items);
            assert_eq!(drawn, drawn_text(&outline_scene.items), "{name}");
            assert!(!drawn.is_empty(), "{name}");
            // Text on a page with turned text is compared letter for
            // letter: poppler reads a line that is not upright with spaces
            // and line breaks of its own between its glyphs.
            let read: fn(&str) -> String = if turned(&text_scene.items) {
                unspaced
            } else {
                upright += 1;
                words
            };
            glyphs += glyph_runs(&text_scene.items)
                .iter()
                .map(|run| run.glyphs.len())
                .sum::<usize>();
            assert_eq!(
                read(&tools.text(&text_path, page as u32 + 1)),
                read(&drawn),
                "{name} page {page}"
            );
            assert_eq!(
                read(&tools.text(&outline_path, page as u32 + 1)),
                "",
                "{name}"
            );

            let text_render = render(&tools, &text_path, page, dpi);
            let outline_render = render(&tools, &outline_path, page, dpi);
            let apart = Apart::of(&text_render, &outline_render);
            assert!(apart.alike(), "{name} page {page}: {apart:?}");
        }
    }
    assert!(glyphs > 220, "{glyphs}");
    assert_eq!(upright, 1);

    // The first page of runs with each glyph moved by 0.1 mm, or with the
    // italic run upright, is not alike: the comparison sees both.
    let as_text = package(runs_document(embedded));
    let as_outlines = package(runs_document(outlines));
    let outline_path = write(
        &folder,
        "runs-outlines.pdf",
        &pdf(&scenes(&as_outlines, &store, "o"), &as_outlines, &store).bytes,
    );
    let outline_render = render(&tools, &outline_path, 0, RUNS_DPI);
    let text_scenes = scenes(&as_text, &store, "o");
    let slanted: Vec<(&str, u16)> = glyph_runs(&text_scenes[0].items)
        .into_iter()
        .filter(|run| run.slant != 0)
        .map(|run| (run.text.as_str(), run.slant))
        .collect();
    assert_eq!(slanted, [("slant ", 213)]);
    let mut moved = text_scenes.clone();
    change_runs(&mut moved[0].items, &|run| {
        for glyph in &mut run.glyphs {
            glyph.x += 100.0;
        }
    });
    let mut upright = text_scenes.clone();
    change_runs(&mut upright[0].items, &|run| run.slant = 0);
    for (name, scene) in [("moved", &moved), ("upright", &upright)] {
        let path = write(
            &folder,
            &format!("runs-{name}.pdf"),
            &pdf(scene, &as_text, &store).bytes,
        );
        let apart = Apart::of(&render(&tools, &path, 0, RUNS_DPI), &outline_render);
        assert!(!apart.alike(), "{name}: {apart:?}");
    }
}

/// Acceptance criterion 3, spike S4's rule: a font whose `fsType` is 2,
/// 0x0102 or 0x0200 is drawn as outlines, which `pdffonts` does not list
/// and which carry no text, with a notice; one whose `fsType` is 0, 4 or 8
/// is embedded.
#[test]
fn fonts_whose_licence_forbids_embedding_are_outlines_with_a_notice() {
    let test = "fonts_whose_licence_forbids_embedding_are_outlines_with_a_notice";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdffonts, Tool::Pdftotext]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let book = face(FACES[0]);
    let bold = face(FACES[1]);
    let values: [u16; 6] = [0x0000, 0x0004, 0x0008, 0x0002, 0x0102, 0x0200];
    let family = |fs_type: u16| format!("Licence {fs_type:#06x}");
    // Each value's Book face, then Bold with fsType 2.
    let mut faces: Vec<Vec<u8>> = values
        .iter()
        .map(|&value| with_fs_type(&book, value))
        .collect();
    faces.push(with_fs_type(&bold, 0x0002));
    let (store, hashes) = store_of(&faces);
    let fonts: Vec<Value> = values
        .iter()
        .enumerate()
        .map(|(index, &value)| {
            json!({"id": format!("f{index}"), "family": family(value), "weight": 400,
                   "style": "normal", "source": {"resource": hashes[index]}})
        })
        .chain([json!({"id": "f6", "family": family(0x0002), "weight": 700,
                       "style": "normal", "source": {"resource": hashes[6]}})])
        .collect();
    let resources: Vec<Value> = faces
        .iter()
        .zip(&hashes)
        .enumerate()
        .map(|(index, (bytes, hash))| {
            json!({"sha256": hash, "name": format!("licence-{index}.ttf"),
                   "mediaType": "font/ttf", "byteLength": bytes.len()})
        })
        .collect();
    let frame = |id: &str, story: &str, y: u64| {
        json!({"id": id, "type": "text", "story": story, "overflow": "no-wrap",
               "transform": {"x": 5000, "y": y, "width": 110000, "height": 8000}})
    };
    let story = |id: &str, font: usize, text: &str| json!({"id": id, "defaults": {"font": format!("f{font}"), "size": 4000}, "text": text});
    let document = |pages: Value, stories: Value| {
        package(json!({
            "format": "makersbrain.studio",
            "version": 6,
            "id": "pdf-licences",
            "title": "Embedding permissions (story E4-24)",
            "createdAt": "2026-12-29T10:00:00Z",
            "modifiedAt": "2026-12-29T10:00:00Z",
            "display": {"unit": "mm"},
            "pages": pages,
            "stories": stories,
            "fonts": fonts,
            "resources": resources,
            "outputs": [{"id": "o", "name": "PDF", "kind": "pdf",
                         "colour": {"space": "srgb"}}],
        }))
    };

    // One document for each value.
    for (index, &value) in values.iter().enumerate() {
        let text = format!("Licence {value:#06x}");
        let one = document(
            json!([{"id": "p", "size": {"width": 120000, "height": 20000},
                    "elements": [frame("t", "s", 5000)]}]),
            json!([story("s", index, &text)]),
        );
        let file = pdf(&scenes(&one, &store, "o"), &one, &store);
        let path = write(&folder, &format!("licence-{value:04x}.pdf"), &file.bytes);
        let listed = tools.fonts(&path);
        let extracted = words(&tools.text(&path, 1));
        if FontEmbedding::from_fs_type(value).embeds_in_pdf() {
            assert!(value & 0x0300 == 0 && value & 0x000E != 2, "{value:#06x}");
            assert_eq!(file.notices, [], "{value:#06x}");
            assert_eq!(listed.len(), 1, "{value:#06x}: {listed:?}");
            assert!(
                listed[0].embedded && listed[0].subset && listed[0].unicode,
                "{value:#06x}: {listed:?}"
            );
            assert_eq!(extracted, text, "{value:#06x}");
        } else {
            assert_eq!(file.notices, [outlined(&family(value))], "{value:#06x}");
            assert_eq!(listed, [], "{value:#06x}");
            assert_eq!(extracted, "", "{value:#06x}");
        }
    }
    let embedded: Vec<u16> = values
        .iter()
        .copied()
        .filter(|&value| FontEmbedding::from_fs_type(value).embeds_in_pdf())
        .collect();
    assert_eq!(embedded, [0x0000, 0x0004, 0x0008]);

    // All six over two pages: 0x0200 and 0 on the first; 2, 4, 0x0102, 8,
    // 2's Bold face and 0x0200 again on the second.
    let all = document(
        json!([
            {"id": "p1", "size": {"width": 120000, "height": 30000},
             "elements": [frame("a", "s5", 5000), frame("b", "s0", 15000)]},
            {"id": "p2", "size": {"width": 120000, "height": 70000},
             "elements": [frame("c", "s3", 5000), frame("d", "s1", 13000),
                          frame("e", "s4", 21000), frame("f", "s2", 29000),
                          frame("g", "s6", 37000), frame("h", "s5b", 45000)]},
        ]),
        json!([
            story("s0", 0, "Installable"),
            story("s1", 1, "Preview and print"),
            story("s2", 2, "Editable"),
            story("s3", 3, "Restricted"),
            story("s4", 4, "Restricted, not subset"),
            story("s5", 5, "Bitmaps only"),
            story("s5b", 5, "Bitmaps only again"),
            story("s6", 6, "Restricted in bold"),
        ]),
    );
    let file = pdf(&scenes(&all, &store, "o"), &all, &store);
    assert_eq!(
        file.notices,
        [
            outlined(&family(0x0200)),
            outlined(&family(0x0002)),
            outlined(&family(0x0102)),
        ]
    );
    let path = write(&folder, "licences.pdf", &file.bytes);
    let listed = tools.fonts(&path);
    assert_eq!(listed.len(), 3, "{listed:?}");
    assert!(
        listed
            .iter()
            .all(|font| font.embedded && font.subset && font.unicode),
        "{listed:?}"
    );
    assert_eq!(words(&tools.text(&path, 1)), "Installable");
    assert_eq!(words(&tools.text(&path, 2)), "Preview and print Editable");

    // Two families whose source is one restricted face: each gets the
    // notice, in the document's order of its fonts.
    let restricted = &hashes[3];
    let length = faces[3].len();
    let shared = package(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-licences-shared",
        "title": "Two families of one face (story E4-24)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": [{"id": "p", "size": {"width": 120000, "height": 20000},
                   "elements": [frame("t", "s", 5000)]}],
        "stories": [{"id": "s", "defaults": {"font": "b", "size": 4000}, "text": "Shared"}],
        "fonts": [
            {"id": "a", "family": "Sign Writer", "weight": 400, "style": "normal",
             "source": {"resource": restricted}},
            {"id": "b", "family": "Label Script", "weight": 400, "style": "normal",
             "source": {"resource": restricted}},
        ],
        "resources": [{"sha256": restricted, "name": "shared.ttf", "mediaType": "font/ttf",
                       "byteLength": length}],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    }));
    let file = pdf(&scenes(&shared, &store, "o"), &shared, &store);
    assert_eq!(
        file.notices,
        [outlined("Sign Writer"), outlined("Label Script")]
    );
}

/// Acceptance criterion 1 on text that a transparency group or a soft mask
/// draws: krilla clips it to the box of its text object, which reaches
/// past the last glyph ([`in_groups`]), so it draws whole, where its
/// outlines draw.
#[test]
fn text_in_a_transparency_group_or_a_soft_mask_draws_whole() {
    let test = "text_in_a_transparency_group_or_a_soft_mask_draws_whole";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm, Tool::Pdftotext]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let faces: Vec<Vec<u8>> = FACES.iter().map(|file| face(file)).collect();
    let restricted: Vec<Vec<u8>> = faces.iter().map(|bytes| with_fs_type(bytes, 2)).collect();
    let mut all = faces.clone();
    all.extend(restricted);
    let (store, hashes) = store_of(&all);
    let (embedded, outlines) = hashes.split_at(2);
    let as_text = package(translucent_document(embedded));
    let as_outlines = package(translucent_document(outlines));
    let mut text_scenes = scenes(&as_text, &store, "o");
    let mut outline_scenes = scenes(&as_outlines, &store, "o");
    in_groups(&mut text_scenes[0]);
    in_groups(&mut outline_scenes[0]);
    let alphas: Vec<u16> = glyph_runs(&text_scenes[0].items)
        .iter()
        .map(|run| run.alpha)
        .collect();
    assert_eq!(alphas[0], 500, "{alphas:?}");
    let slanted = glyph_runs(&text_scenes[0].items)
        .iter()
        .filter(|run| run.slant != 0)
        .count();
    assert_eq!(slanted, 1);
    let text_path = write(
        &folder,
        "translucent-text.pdf",
        &pdf(&text_scenes, &as_text, &store).bytes,
    );
    let outline_path = write(
        &folder,
        "translucent-outlines.pdf",
        &pdf(&outline_scenes, &as_outlines, &store).bytes,
    );
    assert_eq!(
        words(&tools.text(&text_path, 1)),
        words(&drawn_text(&text_scenes[0].items))
    );
    let apart = Apart::of(
        &render(&tools, &text_path, 0, RUNS_DPI),
        &render(&tools, &outline_path, 0, RUNS_DPI),
    );
    assert!(apart.alike(), "{apart:?}");
}

/// Acceptance criterion 2 on what each glyph carries: in the `ToUnicode`
/// map, a glyph's own text, never a tab after it, and a hyphen-minus for a
/// break's U+002D, with no `/ActualText` for the same glyph later.
#[test]
fn a_glyph_carries_the_text_it_draws() {
    let test = "a_glyph_carries_the_text_it_draws";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftotext, Tool::Qpdf]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let no_u2010 = "dejavu-sans-no-u2010.ttf";
    let (store, hashes) = store_of(&[face(FACES[0]), face(no_u2010)]);
    let lengths = [face(FACES[0]).len(), face(no_u2010).len()];
    let frame = |id: &str, y: u32, width: u32, overflow: &str| {
        json!({"id": id, "type": "text", "story": format!("s-{id}"), "overflow": overflow,
               "transform": {"x": 5000, "y": y, "width": width, "height": 30000}})
    };
    let one = |face: usize, elements: Value, stories: Value| {
        package(json!({
            "format": "makersbrain.studio",
            "version": 6,
            "id": "pdf-text-carried",
            "title": "What each glyph carries (story E4-24)",
            "createdAt": "2026-12-29T10:00:00Z",
            "modifiedAt": "2026-12-29T10:00:00Z",
            "display": {"unit": "mm"},
            "pages": [{"id": "p", "size": {"width": 160000, "height": 80000},
                       "elements": elements}],
            "stories": stories,
            "fonts": [{"id": "f", "family": "DejaVu Sans", "weight": 400, "style": "normal",
                       "source": {"resource": hashes[face]}}],
            "resources": [{"sha256": hashes[face], "name": "face.ttf",
                           "mediaType": "font/ttf", "byteLength": lengths[face]}],
            "outputs": [{"id": "o", "name": "PDF", "kind": "pdf",
                         "colour": {"space": "srgb"}}],
        }))
    };
    let story = |id: &str, text: &str| json!({"id": format!("s-{id}"), "defaults": {"font": "f", "size": 6000}, "text": text});
    // Each soft hyphen's word is too wide for its frame, so its line breaks
    // there, before the text's own hyphens are drawn.
    let broken = |face: usize| {
        one(
            face,
            json!([
                frame("a", 5000, 22000, "word-wrap"),
                frame("b", 40000, 150000, "no-wrap")
            ]),
            json!([
                story("a", "extra\u{ad}ordinary"),
                story("b", "an e-mail and a well-known x-ray")
            ]),
        )
    };
    let cases = [
        (
            "tab",
            one(
                0,
                json!([
                    frame("a", 5000, 150000, "no-wrap"),
                    frame("b", 40000, 150000, "no-wrap")
                ]),
                json!([story("a", "Tide\tnote"), story("b", "Ride the tide here")]),
            ),
            "Tide note Ride the tide here",
        ),
        (
            "u2010",
            broken(0),
            "extra- ordinar y an e-mail and a well-known x-ray",
        ),
        (
            "no-u2010",
            broken(1),
            "extra- ordinar y an e-mail and a well-known x-ray",
        ),
    ];
    for (name, document, expected) in cases {
        let scenes = scenes(&document, &store, "o");
        let drawn = drawn_text(&scenes[0].items);
        assert_eq!(words(&drawn), expected, "{name}");
        let path = write(
            &folder,
            &format!("{name}.pdf"),
            &pdf(&scenes, &document, &store).bytes,
        );
        assert_eq!(words(&tools.text(&path, 1)), expected, "{name}");
        let (texts, actual) = to_unicode(&tools, &path);
        assert_eq!(actual, 0, "{name}: {texts:?}");
        // Each glyph maps to one character the text draws, each once.
        let mut characters: Vec<String> = drawn
            .chars()
            .filter(|character| !character.is_control())
            .map(String::from)
            .collect();
        if name == "no-u2010" {
            characters.retain(|character| character != "\u{ad}");
        }
        characters.sort();
        characters.dedup();
        assert_eq!(texts, characters, "{name}");
        let has = |text: &str| texts.iter().any(|mapped| mapped == text);
        match name {
            "tab" => assert!(has("e") && !has("e\t"), "{texts:?}"),
            "u2010" => assert!(has("-") && has("\u{ad}"), "{texts:?}"),
            _ => assert!(has("-") && !has("\u{ad}"), "{texts:?}"),
        }
    }
}

/// Story E4-51 after E4-24: a frame that mixes the bitmap face with an
/// outline face draws its outline runs as text in the subset font, which
/// the `ToUnicode` map gives the outline text alone, and its runs in the
/// bitmap face as dots, which give no text (decision 24).
#[test]
fn a_mixed_frame_s_outline_runs_are_text_and_its_bitmap_runs_dots() {
    let test = "a_mixed_frame_s_outline_runs_are_text_and_its_bitmap_runs_dots";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdffonts, Tool::Pdftotext, Tool::Qpdf]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let book = face(FACES[0]);
    let (store, hashes) = store_of(std::slice::from_ref(&book));
    let document = package(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-text-mixed",
        "title": "A mixed frame in the PDF (story E4-24)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": [{"id": "p", "size": {"width": 60000, "height": 30000}, "elements": [
            {"id": "t", "type": "text", "story": "s", "overflow": "word-wrap",
             "transform": {"x": 5000, "y": 5000, "width": 50000, "height": 20000}},
        ]}],
        "stories": [{
            "id": "s", "defaults": {"font": "dv", "size": 3000}, "text": "Mug CUP 350 tea",
            "runs": [{"text": "Mug "}, {"text": "CUP 350", "font": "bm"}, {"text": " tea"}],
        }],
        "fonts": [
            {"id": "bm", "family": "Built-in 8x8", "weight": 400, "style": "normal",
             "source": {"builtin": "bitmap-8x8"}},
            {"id": "dv", "family": "DejaVu Sans", "weight": 400, "style": "normal",
             "source": {"resource": hashes[0]}},
        ],
        "resources": [{"sha256": hashes[0], "name": FACES[0], "mediaType": "font/ttf",
                       "byteLength": book.len()}],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    }));
    let scenes = scenes(&document, &store, "o");
    let bitmap = |items: &[Item]| -> usize {
        fn count(items: &[Item]) -> usize {
            items
                .iter()
                .map(|item| match item {
                    Item::BitmapText(_) => 1,
                    Item::Group(group) => count(&group.items),
                    _ => 0,
                })
                .sum()
        }
        count(items)
    };
    assert_eq!(bitmap(&scenes[0].items), 1);
    let drawn = drawn_text(&scenes[0].items);
    assert_eq!(words(&drawn), "Mug tea");
    let file = pdf(&scenes, &document, &store);
    assert_eq!(file.notices, []);
    let path = write(&folder, "mixed.pdf", &file.bytes);
    let fonts = tools.fonts(&path);
    assert_eq!(fonts.len(), 1, "{fonts:?}");
    assert!(
        fonts[0].embedded && fonts[0].subset && fonts[0].unicode,
        "{fonts:?}"
    );
    assert_eq!(words(&tools.text(&path, 1)), "Mug tea");
    let (texts, actual) = to_unicode(&tools, &path);
    assert_eq!(texts, [" ", "M", "a", "e", "g", "t", "u"]);
    assert_eq!(actual, 0);
}

/// The notice of text in `family` drawn as outlines because the PDF cannot
/// embed its face.
fn unembeddable(family: &str) -> PdfNotice {
    PdfNotice::FontUnembeddable {
        font: family.to_owned(),
    }
}

/// `sfnt` with a `post` table of version 2 in place of its own, with a
/// glyph count of `names` and as many names, each glyph's the Macintosh
/// name of `.notdef`: the subset of a glyph past them fails.
fn with_names(sfnt: &[u8], names: u16) -> Vec<u8> {
    let mut post = 0x0002_0000_u32.to_be_bytes().to_vec();
    post.extend_from_slice(&table(sfnt, b"post")[4..32]);
    post.extend_from_slice(&names.to_be_bytes());
    post.resize(post.len() + 2 * usize::from(names), 0);
    with_table(sfnt, b"post", &post)
}

/// `sfnt` with its `maxp` table's count of glyphs set to `glyphs`.
fn with_glyph_count(sfnt: &[u8], glyphs: u16) -> Vec<u8> {
    patched(sfnt, b"maxp", 4, &glyphs.to_be_bytes())
}

/// `sfnt` with its `head` table's units per em set to `units`.
fn with_em(sfnt: &[u8], units: u16) -> Vec<u8> {
    patched(sfnt, b"head", 18, &units.to_be_bytes())
}

/// `sfnt` with the table `tag`, which it does not have, added at its end,
/// its record in the table directory in its place by tag, every other
/// table 16 bytes further on, and the `head` table's checksum adjustment
/// written again.
fn with_new_table(sfnt: &[u8], tag: &[u8; 4], table: &[u8]) -> Vec<u8> {
    let tables = usize::from(u16::from_be_bytes([sfnt[4], sfnt[5]]));
    let end = 12 + 16 * tables;
    let mut records: Vec<Vec<u8>> = sfnt[12..end]
        .chunks(16)
        .map(|record| {
            let mut record = record.to_vec();
            let offset = u32_at(&record, 8) + 16;
            record[8..12].copy_from_slice(&offset.to_be_bytes());
            record
        })
        .collect();
    let mut data = sfnt[end..].to_vec();
    data.resize(data.len().next_multiple_of(4), 0);
    let offset = u32::try_from(end + 16 + data.len()).unwrap();
    let length = u32::try_from(table.len()).unwrap();
    let mut record = tag.to_vec();
    for field in [checksum(table), offset, length] {
        record.extend_from_slice(&field.to_be_bytes());
    }
    records.push(record);
    records.sort();
    let mut bytes = sfnt[..12].to_vec();
    bytes[4..6].copy_from_slice(&u16::try_from(tables + 1).unwrap().to_be_bytes());
    bytes.extend(records.concat());
    bytes.extend(data);
    bytes.extend_from_slice(table);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    // `patched` writes the checksum adjustment again.
    patched(&bytes, tag, 0, &table[..4])
}

/// `sfnt` with the records `first` and `second` of its table directory in
/// each other's places.
fn with_records_swapped(sfnt: &[u8], first: usize, second: usize) -> Vec<u8> {
    let mut bytes = sfnt.to_vec();
    let (first, second) = (12 + 16 * first, 12 + 16 * second);
    let record = bytes[first..first + 16].to_vec();
    bytes.copy_within(second..second + 16, first);
    bytes[second..second + 16].copy_from_slice(&record);
    bytes
}

/// `sfnt` with its first table record's tag set to the second's, so that
/// its table directory names one table twice.
fn with_a_tag_twice(sfnt: &[u8]) -> Vec<u8> {
    let mut bytes = sfnt.to_vec();
    bytes.copy_within(28..32, 12);
    bytes
}

/// `sfnt` with a `name` table of `records` in place of its own, each a
/// platform, an encoding, a name ID and its string, the strings in order
/// after `gap` bytes of storage.
fn with_name_records(sfnt: &[u8], records: &[(u16, u16, u16, Vec<u8>)], gap: usize) -> Vec<u8> {
    let count = u16::try_from(records.len()).unwrap();
    let mut name = Vec::new();
    for field in [0, count, 6 + 12 * count] {
        name.extend_from_slice(&field.to_be_bytes());
    }
    let mut storage = vec![0; gap];
    for (platform, encoding, id, string) in records {
        let language = if *platform == 3 { 0x0409 } else { 0 };
        let length = u16::try_from(string.len()).unwrap();
        let offset = u16::try_from(storage.len()).unwrap();
        for field in [*platform, *encoding, language, *id, length, offset] {
            name.extend_from_slice(&field.to_be_bytes());
        }
        storage.extend_from_slice(string);
    }
    name.extend(storage);
    with_table(sfnt, b"name", &name)
}

/// `text` in UTF-16BE, as a Windows name record holds it.
fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

/// `sfnt` with a `name` table of one Windows record of name ID 0 in place
/// of its own, whose string of 16 bytes ends at byte `end` of the table's
/// storage.
fn with_name_ending_at(sfnt: &[u8], end: usize) -> Vec<u8> {
    with_name_records(sfnt, &[(3, 1, 0, utf16("Boundary"))], end - 16)
}

/// `sfnt` with a `name` table of one Windows PostScript name in place of
/// its own: `ascii` letters, then U+666F.
fn with_postscript_name(sfnt: &[u8], ascii: usize) -> Vec<u8> {
    let name = format!("{}\u{666F}", "A".repeat(ascii));
    with_name_records(sfnt, &[(3, 1, 6, utf16(&name))], 0)
}

/// `sfnt` with an `fvar` table of `axes` axes, each from 0 to 1, and no
/// named instance.
fn with_axes(sfnt: &[u8], axes: u16) -> Vec<u8> {
    let mut fvar = Vec::new();
    for field in [1, 0, 16, 2, axes, 20, 0, 4 + 4 * axes] {
        fvar.extend_from_slice(&field.to_be_bytes());
    }
    for axis in 0..axes {
        fvar.extend_from_slice(format!("X{axis:03}").as_bytes());
        for value in [0_u32, 0, 0x0001_0000] {
            fvar.extend_from_slice(&value.to_be_bytes());
        }
        fvar.extend_from_slice(&[0, 0, 1, 0]);
    }
    with_new_table(sfnt, b"fvar", &fvar)
}

/// How many glyphs the face `sfnt` has, as its `maxp` table gives them.
fn glyphs_in(sfnt: &[u8]) -> u16 {
    let maxp = table(sfnt, b"maxp");
    u16::from_be_bytes([maxp[4], maxp[5]])
}

/// `sfnt` with a `CBLC` table that counts `count` bitmap sizes, followed
/// by a size for each of `sizes`, of that many pixels per em wide and
/// high, 32 bits deep and of no glyph, and no `CBDT` table.
fn with_bitmap_sizes(sfnt: &[u8], count: u32, sizes: &[(u8, u8)]) -> Vec<u8> {
    let mut cblc = Vec::new();
    for field in [3_u16, 0] {
        cblc.extend_from_slice(&field.to_be_bytes());
    }
    cblc.extend_from_slice(&count.to_be_bytes());
    // Each size's list of index subtables, of none, at the table's end.
    let end = u32::try_from(8 + 48 * sizes.len()).unwrap();
    for &(wide, high) in sizes {
        let mut size = [0; 48];
        size[..4].copy_from_slice(&end.to_be_bytes());
        size[44..].copy_from_slice(&[wide, high, 32, 1]);
        cblc.extend_from_slice(&size);
    }
    with_new_table(sfnt, b"CBLC", &cblc)
}

/// `sfnt` with an `sbix` table that counts `count` strikes, followed by a
/// record for each of `ppems`, a strike of that many pixels per em and of
/// no glyph.
fn with_strikes(sfnt: &[u8], count: u32, ppems: &[u16]) -> Vec<u8> {
    let records = u32::try_from(ppems.len()).unwrap();
    let glyphs = glyphs_in(sfnt);
    let length = 4 + 4 * (u32::from(glyphs) + 1);
    let mut sbix = Vec::new();
    for field in [1_u16, 1] {
        sbix.extend_from_slice(&field.to_be_bytes());
    }
    sbix.extend_from_slice(&count.to_be_bytes());
    for record in 0..records {
        sbix.extend_from_slice(&(8 + 4 * records + length * record).to_be_bytes());
    }
    for &ppem in ppems {
        for field in [ppem, 72] {
            sbix.extend_from_slice(&field.to_be_bytes());
        }
        // Each glyph's data starts and ends at the strike's end.
        for _ in 0..=glyphs {
            sbix.extend_from_slice(&length.to_be_bytes());
        }
    }
    with_new_table(sfnt, b"sbix", &sbix)
}

/// `sfnt` with a `cmap` table of one format 12 subtable in place of its
/// own, which maps the space and `a` to `z` to their glyphs in `sfnt`, but
/// `letter`, which it maps to `glyph`.
fn with_wide_map(sfnt: &[u8], letter: char, glyph: u32) -> Vec<u8> {
    let outlines = GlyphOutlines::new(sfnt).unwrap();
    let mut groups = Vec::new();
    for character in std::iter::once(' ').chain('a'..='z') {
        let to = if character == letter {
            glyph
        } else {
            outlines.glyph_for(character).unwrap()
        };
        for field in [u32::from(character), u32::from(character), to] {
            groups.extend_from_slice(&field.to_be_bytes());
        }
    }
    let count = u32::try_from(groups.len() / 12).unwrap();
    let mut cmap = Vec::new();
    for field in [0_u16, 1, 3, 10] {
        cmap.extend_from_slice(&field.to_be_bytes());
    }
    cmap.extend_from_slice(&12_u32.to_be_bytes());
    cmap.extend_from_slice(&[0, 12, 0, 0]);
    for field in [16 + 12 * count, 0, count] {
        cmap.extend_from_slice(&field.to_be_bytes());
    }
    cmap.extend(groups);
    with_table(sfnt, b"cmap", &cmap)
}

/// The scenes of a document of one page for each text of `pages`: a frame
/// of the text at half opacity in the font of family `family`, whose face
/// is `sfnt`, below a frame in DejaVu Sans Bold. With the document and the
/// store of its faces.
fn pages_of(
    family: &str,
    sfnt: &[u8],
    pages: &[&str],
) -> (Vec<PageScene>, StudioDocument, ResourceStore) {
    let bold = face(FACES[1]);
    let (store, hashes) = store_of(&[bold.clone(), sfnt.to_vec()]);
    let page_values: Vec<Value> = (0..pages.len())
        .map(|index| {
            json!({"id": format!("p{index}"), "size": {"width": 120000, "height": 30000},
            "elements": [
                {"id": format!("b{index}"), "type": "text", "story": format!("b{index}"),
                 "overflow": "no-wrap",
                 "transform": {"x": 5000, "y": 5000, "width": 110000, "height": 8000}},
                {"id": format!("t{index}"), "type": "text", "story": format!("t{index}"),
                 "overflow": "no-wrap", "opacity": 500,
                 "transform": {"x": 5000, "y": 15000, "width": 110000, "height": 8000}},
            ]})
        })
        .collect();
    let mut stories = Vec::new();
    for (index, text) in pages.iter().enumerate() {
        stories.push(json!({"id": format!("b{index}"),
            "defaults": {"font": "bold", "size": 4000}, "text": "Subset bold"}));
        stories.push(json!({"id": format!("t{index}"),
            "defaults": {"font": "face", "size": 4000}, "text": text}));
    }
    let document = package(json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-text-pages",
        "title": "A face over pages (story E4-24)",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "pages": page_values,
        "stories": stories,
        "fonts": [
            {"id": "bold", "family": "DejaVu Sans", "weight": 700, "style": "normal",
             "source": {"resource": hashes[0]}},
            {"id": "face", "family": family, "weight": 400, "style": "normal",
             "source": {"resource": hashes[1]}},
        ],
        "resources": [
            {"sha256": hashes[0], "name": FACES[1], "mediaType": "font/ttf",
             "byteLength": bold.len()},
            {"sha256": hashes[1], "name": "face.ttf", "mediaType": "font/ttf",
             "byteLength": sfnt.len()},
        ],
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
    }));
    let scenes = scenes(&document, &store, "o");
    (scenes, document, store)
}

/// The text of DejaVu Sans Book that draws the letter of the highest glyph
/// of `a` to `z` last, after letters with lower glyphs, and that glyph.
fn last_glyph_text(book: &[u8]) -> (String, u32) {
    let outlines = GlyphOutlines::new(book).unwrap();
    let glyph = |letter: char| outlines.glyph_for(letter).unwrap();
    let last = ('a'..='z').max_by_key(|&letter| glyph(letter)).unwrap();
    let before: Vec<char> = ['a', 'b', 'c', 'd']
        .into_iter()
        .filter(|&letter| letter != last)
        .collect();
    assert!(
        before
            .iter()
            .chain(&[' '])
            .all(|&letter| glyph(letter) < glyph(last))
    );
    let text = before
        .iter()
        .map(char::to_string)
        .collect::<Vec<_>>()
        .join(" ");
    (format!("{text} {last}"), glyph(last))
}

/// A face whose licence lets a PDF embed it but which krilla cannot read
/// as the layout does, or cannot subset, is drawn as outlines with the
/// notice that the PDF cannot embed it, and the PDF is written: krilla
/// would otherwise refuse the whole export when it writes the document, or
/// stop it. Faces with malformed `post`, `head`, `hhea`, `name`, `fvar` and
/// `cmap` tables, one whose first page draws the glyph its `maxp` table's
/// count of glyphs names, the first past them, and faces with a malformed
/// table directory and with malformed colour bitmap strike sizes, each in
/// a face of its own.
#[test]
fn a_face_krilla_cannot_subset_is_outlines_with_a_notice() {
    let test = "a_face_krilla_cannot_subset_is_outlines_with_a_notice";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdffonts, Tool::Pdftotext]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    // DejaVu's `post` table is of version 3, 32 bytes, without glyph names.
    // One of version 2 holds a glyph count after those 32 bytes, then a
    // name for each glyph.
    let book = face(FACES[0]);
    let short = patched(&book, b"post", 0, &0x0002_0000_u32.to_be_bytes());
    let nameless = with_names(&book, 0);
    let (last_text, last) = last_glyph_text(&book);
    let few = with_names(&book, u16::try_from(last).unwrap());
    let (small, large) = (with_em(&book, 15), with_em(&book, 16_385));
    let hhea = with_table(&book, b"hhea", &table(&book, b"hhea")[..30]);
    let wide = with_wide_map(&book, 'c', 70_000);
    let at_count = with_glyph_count(&book, u16::try_from(last).unwrap());
    let (long, longer) = (
        with_postscript_name(&book, 108),
        with_postscript_name(&book, 114),
    );
    let past = with_name_ending_at(&book, 0x1_0000);
    let axes = with_axes(&book, 65);
    let (unsorted, twice) = (with_records_swapped(&book, 0, 1), with_a_tag_twice(&book));
    let (sizes, strikes) = (
        with_bitmap_sizes(&book, 2, &[(1, 1), (1, 0)]),
        with_strikes(&book, 2, &[1, 0]),
    );
    let broken: [(&str, &[u8], &str); 16] = [
        ("Short Post", &short, "Short post"),
        ("Nameless Post", &nameless, "No names"),
        ("Few Names", &few, &last_text),
        ("Small Em", &small, "Small em"),
        ("Large Em", &large, "Large em"),
        ("Short Hhea", &hhea, "Short hhea"),
        ("Wide Map", &wide, "a b c"),
        ("At Count", &at_count, &last_text),
        ("Long Name", &long, "Long name"),
        ("Longer Name", &longer, "Longer name"),
        ("Name Past", &past, "Name past"),
        ("Many Axes", &axes, "Many axes"),
        ("Unsorted", &unsorted, "Unsorted"),
        ("Twice", &twice, "Twice"),
        ("Bitmap Sizes", &sizes, "Bitmap sizes"),
        ("Strikes", &strikes, "Strikes"),
    ];
    for (family, sfnt, text) in broken {
        assert!(FontEmbedding::of(sfnt).embeds_in_pdf(), "{family}");
        let (scenes, document, store) = pages_of(family, sfnt, &[text]);
        let file = pdf(&scenes, &document, &store);
        assert_eq!(file.notices, [unembeddable(family)], "{family}");
        let path = write(&folder, &format!("{family}.pdf"), &file.bytes);
        let fonts = tools.fonts(&path);
        assert_eq!(fonts.len(), 1, "{family}: {fonts:?}");
        assert!(fonts[0].name.ends_with("+DejaVuSans-Bold"), "{fonts:?}");
        assert_eq!(words(&tools.text(&path, 1)), "Subset bold", "{family}");
    }
    // The face that names all but one of the glyphs the page draws is text
    // where it draws only those, as is the face whose character map maps a
    // letter past its glyphs where the page draws only the others.
    let (scenes, document, store) = pages_of("Few Names", &few, &["a b c"]);
    assert_eq!(pdf(&scenes, &document, &store).notices, []);
    let (scenes, document, store) = pages_of("Wide Map", &wide, &["a b"]);
    assert_eq!(pdf(&scenes, &document, &store).notices, []);
}

/// A face just inside each limit the faces above pass is drawn as text:
/// units per em at either end of OpenType's range, a `name` record that
/// ends at the last byte a 16-bit offset reaches, a long PostScript name
/// that krilla shortens between two characters, 64 axes, `CBLC` and `sbix`
/// tables of sized strikes, each with a record past the count it gives,
/// which is not read, a `CBLC` table that counts more sizes than it holds,
/// and a `CBLC` size whose width alone is unset, which krilla does not
/// read.
#[test]
fn a_face_just_inside_each_limit_is_text() {
    let book = face(FACES[0]);
    let faces = [
        ("Em 16", with_em(&book, 16)),
        ("Em 16384", with_em(&book, 16_384)),
        ("Name End", with_name_ending_at(&book, 0xFFFF)),
        ("Long Name", with_postscript_name(&book, 109)),
        ("Axes", with_axes(&book, 64)),
        (
            "Bitmap Sizes",
            with_bitmap_sizes(&book, 1, &[(1, 1), (1, 0)]),
        ),
        ("Many Sizes", with_bitmap_sizes(&book, u32::MAX, &[(1, 1)])),
        ("Bitmap Width", with_bitmap_sizes(&book, 1, &[(0, 1)])),
        ("Strikes", with_strikes(&book, 1, &[1, 0])),
    ];
    for (family, sfnt) in faces {
        let (scenes, document, store) = pages_of(family, &sfnt, &["Inside"]);
        assert_eq!(pdf(&scenes, &document, &store).notices, [], "{family}");
    }
}

/// A face krilla cannot subset with a glyph only a later page draws, which
/// the trial of the page that first draws it does not see, is drawn as
/// outlines with the notice by [`write_pdf`], which writes the document
/// again; a [`PdfWriter`] refuses the document with
/// [`PdfErrorCode::Write`].
#[test]
fn a_face_krilla_cannot_subset_on_a_later_page_is_outlines_with_a_notice() {
    let book = face(FACES[0]);
    let (last_text, last) = last_glyph_text(&book);
    let few = with_names(&book, u16::try_from(last).unwrap());
    let (before, after) = last_text.rsplit_once(' ').unwrap();
    let (scenes, document, store) = pages_of("Few Names", &few, &[before, after]);
    let file = pdf(&scenes, &document, &store);
    assert_eq!(file.notices, [unembeddable("Few Names")]);
    let mut sources = PdfSources::new(&document);
    sources.store = Some(&store);
    let mut writer = PdfWriter::new(&PdfOptions::default());
    for scene in &scenes {
        writer.add_page(scene, &sources).unwrap();
    }
    assert_eq!(writer.finish().unwrap_err().code, PdfErrorCode::Write);
    // Each page alone is text.
    for page in [before, after] {
        let (scenes, document, store) = pages_of("Few Names", &few, &[page]);
        let notices = pdf(&scenes, &document, &store).notices;
        assert_eq!(notices.is_empty(), page == before, "{page}");
    }
    // A glyph past the face's glyphs that only a later page draws, from a
    // malformed character map, is shown as glyph 0, and the face is text.
    let wide = with_wide_map(&book, 'c', 70_000);
    let (scenes, document, store) = pages_of("Wide Map", &wide, &["a b", "c"]);
    assert_eq!(pdf(&scenes, &document, &store).notices, []);
}
