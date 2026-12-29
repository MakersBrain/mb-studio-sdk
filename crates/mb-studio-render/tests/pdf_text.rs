// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-24: the PDF backend writes glyph runs as text in subset fonts,
//! or as outlines where a font's licence forbids embedding it.
//!
//! - Text draws where its outlines draw. The nine frames along paths of
//!   `fixtures/scene/text-path/` (story E4-13), and a page of runs in red,
//!   italic in an upright face, underlined, with a tab and ligatures, in a
//!   frame turned by 30 degrees and in two lines, are each written once in
//!   DejaVu Sans as it is, as text, and once in copies of it whose `fsType`
//!   is 2, as the outlines E4-23 drew. poppler renders both alike, within
//!   [`Apart::alike`], at 300 and 600 dpi. The runs page with each glyph
//!   moved by 0.1 mm, or with the italic run drawn upright, is not alike,
//!   so the comparison sees what it is for.
//! - Each PDF of text lists one embedded subset font with its `ToUnicode`
//!   map for each face (`pdffonts`), and its text (`pdftotext -raw`) is the
//!   text its glyph runs carry, white space aside; each PDF of outlines
//!   lists no font and holds no text, and the backend returns the notice
//!   `export.font_outlined` for DejaVu Sans, once.
//! - Spike S4's rule, X5: fonts whose `fsType` is 0, 4 or 8 are embedded,
//!   and fonts whose `fsType` is 2, 0x0102 or 0x0200 are drawn as outlines
//!   with the notice. A document of all six over two pages lists three fonts
//!   and returns the notices of the other three families in the order its
//!   pages first draw them, each family once, two faces of one of them
//!   included.
//!
//! The test fonts are DejaVu Sans Book and Bold from `fixtures/layout/fonts/`
//! with the `fsType` of their OS/2 table changed in memory, and the table's
//! checksum and the font's checksum adjustment written again
//! ([`with_fs_type`]); no changed font is committed. DejaVu's licence, which
//! `NOTICE.md` gives, lets the fonts be changed under names without
//! "Bitstream" or "Vera"; the copies keep DejaVu's names.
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

use std::fs;
use std::path::{Path, PathBuf};

use mb_studio_render::backend::pdf::{PdfFile, PdfNotice, PdfOptions, PdfSources, write_pdf};
use mb_studio_render::font_embedding::FontEmbedding;
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{Item, PageScene, SceneOptions, build_page_by_id};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::{Value, json};

use drawn_text::{drawn_text, glyph_runs, letters};
use pdf_support::{PdfTools, Rgb, Tool};

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout/fonts");
const TEXT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/scene/text-path");

/// DejaVu Sans Book and Bold.
const FACES: [&str; 2] = ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"];

/// The resolution of the renders of the runs page compared.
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

/// `sfnt` with the `fsType` of its OS/2 table set to `fs_type`, the
/// table's checksum and the `head` table's checksum adjustment written
/// again, as the OpenType specification computes them.
fn with_fs_type(sfnt: &[u8], fs_type: u16) -> Vec<u8> {
    let mut bytes = sfnt.to_vec();
    let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let record = |tag: &[u8; 4]| {
        (0..tables)
            .map(|index| 12 + 16 * index)
            .find(|&record| &bytes[record..record + 4] == tag)
            .unwrap_or_else(|| panic!("no {} table", String::from_utf8_lossy(tag)))
    };
    let (os2, head) = (record(b"OS/2"), record(b"head"));
    let place = |record: usize| {
        (
            u32_at(&bytes, record + 8) as usize,
            u32_at(&bytes, record + 12) as usize,
        )
    };
    let (os2_offset, os2_length) = place(os2);
    let (head_offset, _) = place(head);
    bytes[os2_offset + 8..os2_offset + 10].copy_from_slice(&fs_type.to_be_bytes());
    let table = checksum(&bytes[os2_offset..os2_offset + os2_length]);
    bytes[os2 + 4..os2 + 8].copy_from_slice(&table.to_be_bytes());
    bytes[head_offset + 8..head_offset + 12].fill(0);
    let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&bytes));
    bytes[head_offset + 8..head_offset + 12].copy_from_slice(&adjustment.to_be_bytes());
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

/// A page of 120 by 80 mm of runs: red, italic in an upright face,
/// underlined, with a tab and ligatures, in a frame turned by 30 degrees,
/// and in two lines; its faces those of `hashes`, Book then Bold.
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
        "pages": [{"id": "p", "size": {"width": 120000, "height": 80000}, "elements": [
            {"id": "one", "type": "text", "story": "s-runs", "overflow": "no-wrap",
             "transform": {"x": 5000, "y": 5000, "width": 110000, "height": 10000}},
            {"id": "two", "type": "text", "story": "s-turned", "overflow": "no-wrap",
             "transform": {"x": 15000, "y": 25000, "width": 70000, "height": 12000,
                           "rotation": 30000}},
            {"id": "three", "type": "text", "story": "s-lines", "overflow": "word-wrap",
             "transform": {"x": 60000, "y": 50000, "width": 50000, "height": 25000}},
        ]}],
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

/// Every glyph run of `items` changed by `change`.
fn change_runs(items: &mut [Item], change: &impl Fn(&mut mb_studio_render::scene::GlyphRun)) {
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
    // The 200 by 200 mm text-path page at 300 dpi, the runs page at 600:
    // a pixel of 42 µm, so that a glyph 0.1 mm out of place is not alike.
    for (name, output, document, dpi) in [
        (
            "text-path",
            "o-pdf",
            text_path_document as fn(&[String]) -> Value,
            300,
        ),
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

        let fonts = tools.fonts(&text_path);
        assert_eq!(fonts.len(), 2, "{name}: {fonts:?}");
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
            glyphs += glyph_runs(&text_scene.items)
                .iter()
                .map(|run| run.glyphs.len())
                .sum::<usize>();
            assert_eq!(
                letters(&tools.text(&text_path, page as u32 + 1)),
                letters(&drawn),
                "{name} page {page}"
            );
            assert_eq!(
                letters(&tools.text(&outline_path, page as u32 + 1)),
                "",
                "{name}"
            );

            let text_render = render(&tools, &text_path, page, dpi);
            let outline_render = render(&tools, &outline_path, page, dpi);
            let apart = Apart::of(&text_render, &outline_render);
            assert!(apart.alike(), "{name} page {page}: {apart:?}");
        }
    }
    assert!(glyphs > 200, "{glyphs}");

    // The runs page with each glyph moved by 0.1 mm, or with the italic run
    // upright, is not alike: the comparison sees both.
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
        let extracted = letters(&tools.text(&path, 1));
        if FontEmbedding::from_fs_type(value).embeds_in_pdf() {
            assert!(value & 0x0300 == 0 && value & 0x000F != 2, "{value:#06x}");
            assert_eq!(file.notices, [], "{value:#06x}");
            assert_eq!(listed.len(), 1, "{value:#06x}: {listed:?}");
            assert!(
                listed[0].embedded && listed[0].subset && listed[0].unicode,
                "{value:#06x}: {listed:?}"
            );
            assert_eq!(extracted, letters(&text), "{value:#06x}");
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
    assert_eq!(letters(&tools.text(&path, 1)), letters("Installable"));
    assert_eq!(
        letters(&tools.text(&path, 2)),
        letters("Preview and print Editable")
    );
}
