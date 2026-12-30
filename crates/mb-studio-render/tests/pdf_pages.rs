// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-23: PDF pages from page scenes (`backend::pdf`).
//!
//! - Every page of the 18 converted goldens and of `fixtures/v6/valid`, each
//!   through its profile, writes a PDF that `qpdf --check` passes, whose
//!   media and bleed boxes are the scene's bleed box and whose trim box is
//!   the page (`pdfinfo -box`), and that poppler draws at 4 pixels a
//!   millimetre as the reference render of its scene draws it, within the
//!   tolerance of [`Comparison`]. The reference (`pdf_pages/reference.rs`)
//!   stands in for story E4-18's render, which does not exist yet.
//! - Story E4-24: in each of those PDFs, every font `pdffonts` lists is
//!   embedded, a subset and has a `ToUnicode` map, one for each face the
//!   document's glyph runs draw, and `pdftotext -raw` gives each page the
//!   text its glyph runs carry, in the order they are drawn, word for
//!   word, white space aside (`support/drawn_text.rs`);
//!   `tests/scene_text.rs` holds the glyph runs' text to the stories'. Text
//!   in the built-in bitmap face, a barcode's human-readable line included,
//!   is drawn as dots (decision 19), not glyph runs, and gives no text until
//!   story E4-52 (decision 24), beside outline text in a mixed frame too
//!   (story E4-51). `tests/pdf_text.rs` holds the rest of E4-24.
//! - In the `groups` golden each translucent element is composited once
//!   where they overlap, and a translucent shape's outline does not darken
//!   its fill.
//! - A placed SVG adds no image but those it embeds, and an image drawn on
//!   ten pages is embedded once (`pdfimages -list`); a JPEG keeps its bytes
//!   and a PNG its pixels (`pdfimages -j`, `pdfimages -png`); an image is
//!   drawn whole and clipped to its crop, its target or the element's box,
//!   whichever is inside, on every side.
//! - Clips, transforms and paints that no golden draws, on a page written
//!   for this test, draw as the reference draws them: on the page, element
//!   by element, and in the later periods of its radial gradients.
//! - The same pages give the same bytes, with no creation date unless one
//!   is given and an id from their content.
//! - A page whose resources cannot be read is refused, and the writer goes
//!   on.
//!
//! The PDF tools come from `PATH` (`tests/pdf_support`). The crate archive,
//! which cannot build `pdf`, leaves this file and `tests/pdf_pages/` out.
#![cfg(all(
    feature = "model",
    feature = "v5",
    feature = "pdf",
    feature = "text-layout"
))]

#[path = "support/corpus.rs"]
mod corpus;
#[path = "support/drawn_text.rs"]
mod drawn_text;
#[allow(dead_code)]
mod pdf_support;
#[path = "pdf_pages/reference.rs"]
mod reference;
mod scene_support;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use mb_studio_render::backend::pdf::{
    PdfDate, PdfErrorCode, PdfOptions, PdfSources, PdfWriter, write_pdf,
};
use mb_studio_render::layout::TextEngine;
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{
    GlyphOutlines, Item, PageScene, SceneOptions, build_page_by_id, build_page_partial_by_id,
    decode_image,
};
use mb_studio_render::store::sha256_hex;
use resvg::tiny_skia::Pixmap;
use serde_json::{Value, json};

use drawn_text::{drawn_text, glyph_runs, words};
use pdf_support::{PdfTools, Rgb, Tool};
use scene_support::{Named, profile_for, read_documents};

/// Pixels per micrometre of the renders the criteria compare: 4 a
/// millimetre.
const SCALE: f64 = 0.004;

/// The 18 converted goldens and the documents of `fixtures/v6/valid`.
fn documents() -> Vec<Named> {
    let mut documents = read_documents(&corpus::goldens(), ".mbs.json");
    assert_eq!(documents.len(), 18);
    let valid = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/v6/valid");
    documents.extend(read_documents(&valid, ".json"));
    documents
}

/// The document named `name` among [`documents`].
fn named(name: &str) -> Named {
    documents()
        .into_iter()
        .find(|named| named.name == name)
        .unwrap()
}

/// The scene of every page of `document`, each through its profile, laid
/// out with `engine`; what is pending is left out of the scene, as
/// `build_page_partial` leaves it.
fn scenes(document: &StudioDocument, engine: &RefCell<TextEngine>) -> Vec<PageScene> {
    let options = SceneOptions {
        text: Some(engine),
        ..SceneOptions::default()
    };
    document
        .pages
        .iter()
        .map(|page| {
            let id = page.id.as_str();
            build_page_partial_by_id(document, id, profile_for(document, id), &options)
                .unwrap_or_else(|error| panic!("{id}: {error}"))
                .0
        })
        .collect()
}

/// The size in pixels of a render of the scene's bleed box at [`SCALE`].
fn pixels(scene: &PageScene) -> (u32, u32) {
    let bleed = scene.bleed_box();
    (
        (bleed.width * SCALE).round() as u32,
        (bleed.height * SCALE).round() as u32,
    )
}

/// Writes `bytes` to `name` in the test's scratch folder.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// A pixel of the reference render, which is opaque.
fn reference_at(reference: &Pixmap, x: u32, y: u32) -> [u8; 3] {
    let pixel = reference.pixel(x, y).unwrap().demultiply();
    [pixel.red(), pixel.green(), pixel.blue()]
}

/// How far apart two colours are: their largest difference in a channel.
fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3)
        .map(|channel| a[channel].abs_diff(b[channel]))
        .max()
        .unwrap()
}

/// Where poppler's render of a page differs from the reference render of
/// its scene, at the same size.
///
/// Two renderers do not agree pixel for pixel where an edge crosses a
/// pixel: poppler samples a pixel's coverage on a 4 by 4 grid where
/// tiny-skia computes it, smooths an image it enlarges less than 4 times
/// whatever its `/Interpolate`, rounds an image's edges and a tiling
/// pattern's cells to whole pixels, and a bar of a barcode is a fraction of
/// a pixel wide at 4 pixels a millimetre. So the renders are compared in
/// two ways, each with its own tolerance:
///
/// - where both are flat, every channel of the 5 by 5 pixels about a pixel
///   within 4 levels in each, the insides of shapes, they agree within
///   [`FLAT_TOLERANCE`]: each colour, alpha and composite;
/// - everywhere, both averaged over 5 by 5 pixels, 1.25 mm, and each pixel
///   held to the nearest of the other's 3 by 3 pixels about it, both ways:
///   within [`BLURRED_TOLERANCE`], and over 16 on at most
///   [`BLURRED_SHARE`] of the page.
#[derive(Debug)]
struct Comparison {
    /// The largest difference where both renders are flat, and where.
    flat: (u8, (u32, u32)),
    /// The largest difference of the averaged renders, and where.
    blurred: (f64, (u32, u32)),
    /// The share of the page where the averaged renders differ by more
    /// than 16.
    blurred_share: f64,
}

/// See [`Comparison`].
const FLAT_TOLERANCE: u8 = 4;
/// See [`Comparison`].
const BLURRED_TOLERANCE: f64 = 64.0;
/// See [`Comparison`].
const BLURRED_SHARE: f64 = 0.05;

impl Comparison {
    /// The comparison of the whole page.
    fn of(poppler: &Rgb, reference: &Pixmap) -> Comparison {
        let region = [0, 0, reference.width(), reference.height()];
        Comparison::within(poppler, reference, region)
    }

    /// The comparison of the pixels of `region`, its left, top, right and
    /// bottom edges in pixels, each render averaged with the pixels about
    /// it, inside or outside the region.
    fn within(poppler: &Rgb, reference: &Pixmap, region: [u32; 4]) -> Comparison {
        let (width, height) = (reference.width(), reference.height());
        assert_eq!((poppler.width, poppler.height), (width, height));
        let [left, top, right, bottom] = region;
        let (right, bottom) = (right.min(width), bottom.min(height));
        assert!(left < right && top < bottom, "{region:?}");
        let renders: [Vec<[u8; 3]>; 2] = [
            (0..height)
                .flat_map(|y| (0..width).map(move |x| poppler.at(x, y)))
                .collect(),
            (0..height)
                .flat_map(|y| (0..width).map(move |x| reference_at(reference, x, y)))
                .collect(),
        ];
        let at = |x: u32, y: u32| (y * width + x) as usize;
        let around = |x: u32, y: u32, reach: u32| {
            (y.saturating_sub(reach)..=(y + reach).min(height - 1)).flat_map(move |ny| {
                (x.saturating_sub(reach)..=(x + reach).min(width - 1)).map(move |nx| (nx, ny))
            })
        };
        let flat = |render: &[[u8; 3]], x: u32, y: u32| {
            let mut low = [u8::MAX; 3];
            let mut high = [0; 3];
            for (nx, ny) in around(x, y, 2) {
                for channel in 0..3 {
                    low[channel] = low[channel].min(render[at(nx, ny)][channel]);
                    high[channel] = high[channel].max(render[at(nx, ny)][channel]);
                }
            }
            (0..3).all(|channel| high[channel] - low[channel] <= 4)
        };
        let blurred: Vec<Vec<[f64; 3]>> = renders
            .iter()
            .map(|render| {
                (0..height)
                    .flat_map(|y| (0..width).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let mut sum = [0.0; 3];
                        let mut count = 0.0;
                        for (nx, ny) in around(x, y, 2) {
                            for channel in 0..3 {
                                sum[channel] += f64::from(render[at(nx, ny)][channel]);
                            }
                            count += 1.0;
                        }
                        sum.map(|total| total / count)
                    })
                    .collect()
            })
            .collect();
        let nearest = |from: &[[f64; 3]], to: &[[f64; 3]], x: u32, y: u32| {
            around(x, y, 1)
                .map(|(nx, ny)| {
                    (0..3)
                        .map(|channel| (from[at(x, y)][channel] - to[at(nx, ny)][channel]).abs())
                        .fold(0.0, f64::max)
                })
                .fold(f64::MAX, f64::min)
        };
        let mut comparison = Comparison {
            flat: (0, (0, 0)),
            blurred: (0.0, (0, 0)),
            blurred_share: 0.0,
        };
        let mut over = 0;
        for y in top..bottom {
            for x in left..right {
                if flat(&renders[0], x, y) && flat(&renders[1], x, y) {
                    let difference = distance(renders[0][at(x, y)], renders[1][at(x, y)]);
                    if difference > comparison.flat.0 {
                        comparison.flat = (difference, (x, y));
                    }
                }
                let difference = nearest(&blurred[0], &blurred[1], x, y).max(nearest(
                    &blurred[1],
                    &blurred[0],
                    x,
                    y,
                ));
                if difference > comparison.blurred.0 {
                    comparison.blurred = (difference, (x, y));
                }
                if difference > 16.0 {
                    over += 1;
                }
            }
        }
        comparison.blurred_share = f64::from(over) / f64::from((right - left) * (bottom - top));
        comparison
    }

    fn within_tolerance(&self) -> bool {
        self.within_tolerance_in_a_box() && self.blurred_share <= BLURRED_SHARE
    }

    /// Within the tolerance but for the share, for a region drawn over with
    /// a dense gradient, whose stops jump at each period: a box about one
    /// element.
    fn within_tolerance_in_a_box(&self) -> bool {
        self.flat.0 <= FLAT_TOLERANCE && self.blurred.0 <= BLURRED_TOLERANCE
    }
}

/// A page's boxes, as `pdfinfo -box` prints them, in points.
#[derive(Debug, Default)]
struct Boxes {
    media: [f64; 4],
    bleed: [f64; 4],
    trim: [f64; 4],
}

/// The boxes of each page of `pdf`.
fn boxes(tools: &PdfTools, pdf: &Path, pages: usize) -> Vec<Boxes> {
    let text = tools.run_text(
        Tool::Pdfinfo,
        [
            "-box".into(),
            "-f".into(),
            "1".into(),
            "-l".into(),
            pages.to_string(),
            pdf.display().to_string(),
        ],
    );
    let mut boxes: Vec<Boxes> = (0..pages).map(|_| Boxes::default()).collect();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let ["Page", page, kind, x1, y1, x2, y2] = words.as_slice() else {
            continue;
        };
        if !kind.ends_with("Box:") {
            continue;
        }
        let page: usize = page.parse().unwrap();
        let corners = [x1, y1, x2, y2].map(|value| value.parse::<f64>().unwrap());
        match *kind {
            "MediaBox:" => boxes[page - 1].media = corners,
            "BleedBox:" => boxes[page - 1].bleed = corners,
            "TrimBox:" => boxes[page - 1].trim = corners,
            _ => {}
        }
    }
    boxes
}

/// A length in micrometres in points.
fn points(micrometres: f64) -> f64 {
    micrometres * 72.0 / 25_400.0
}

/// One image a page draws, as `pdfimages -list` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    page: usize,
    /// `image` or `smask`.
    kind: String,
    width: u32,
    height: u32,
    /// `image` (Flate) or `jpeg` (DCT).
    encoding: String,
    /// Its object number: one per image the PDF holds.
    object: u32,
}

/// Every image the pages of `pdf` draw, a row each time one is drawn.
fn listed(tools: &PdfTools, pdf: &Path) -> Vec<Listed> {
    let text = tools.run_text(Tool::Pdfimages, ["-list".into(), pdf.display().to_string()]);
    text.lines()
        .skip(2)
        .map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            Listed {
                page: words[0].parse().unwrap(),
                kind: words[2].to_owned(),
                width: words[3].parse().unwrap(),
                height: words[4].parse().unwrap(),
                encoding: words[8].to_owned(),
                object: words[10].parse().unwrap(),
            }
        })
        .collect()
}

/// Every image item of `items`, inside groups too.
fn images(items: &[Item]) -> Vec<&mb_studio_render::scene::Image> {
    items
        .iter()
        .flat_map(|item| match item {
            Item::Image(image) => vec![image],
            Item::Group(group) => images(&group.items),
            _ => Vec::new(),
        })
        .collect()
}

/// Acceptance criterion 1: every page of the corpus and of
/// `fixtures/v6/valid` passes `qpdf --check`, has its boxes, and draws as
/// its scene. The goldens' faces come from the text engine that laid them
/// out, the valid documents' from their own resources.
#[test]
fn every_corpus_page_passes_qpdf_has_its_boxes_and_draws_as_its_scene() {
    let test = "every_corpus_page_passes_qpdf_has_its_boxes_and_draws_as_its_scene";
    let Some(tools) = PdfTools::find(
        test,
        &[
            Tool::Qpdf,
            Tool::Pdfinfo,
            Tool::Pdftoppm,
            Tool::Pdffonts,
            Tool::Pdftotext,
        ],
    ) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let mut failures = Vec::new();
    let mut pages = 0;
    let mut with_text = BTreeSet::new();
    for (index, named) in documents().into_iter().enumerate() {
        let document = &named.document;
        let engine = RefCell::new(TextEngine::new());
        let scenes = scenes(document, &engine);
        let engine = engine.borrow();
        let mut sources = PdfSources::new(document);
        if index < 18 {
            sources.text = Some(&engine);
        }
        let bytes = write_pdf(&scenes, &sources, &PdfOptions::default())
            .unwrap_or_else(|error| panic!("{}: {error}", named.name))
            .bytes;
        let pdf = write(&folder, &format!("{}.pdf", named.name), &bytes);
        let check = tools.run_text(Tool::Qpdf, ["--check".into(), pdf.display().to_string()]);
        assert!(
            check.contains("No syntax or stream encoding errors found"),
            "{}: {check}",
            named.name
        );
        // Story E4-24: each face the glyph runs draw is one embedded subset
        // font with its `ToUnicode` map, and each page's text is its glyph
        // runs'.
        let faces: BTreeSet<&str> = scenes
            .iter()
            .flat_map(|scene| glyph_runs(&scene.items))
            .map(|run| run.font.as_str())
            .collect();
        let fonts = tools.fonts(&pdf);
        assert_eq!(fonts.len(), faces.len(), "{}: {fonts:?}", named.name);
        for font in &fonts {
            let tag = font.name.split_once('+').map_or("", |(tag, _)| tag);
            assert!(
                font.embedded
                    && font.subset
                    && font.unicode
                    && font.encoding == "Identity-H"
                    && tag.len() == 6
                    && tag.bytes().all(|byte| byte.is_ascii_uppercase()),
                "{}: {font:?}",
                named.name
            );
        }
        for (page, scene) in scenes.iter().enumerate() {
            let drawn = words(&drawn_text(&scene.items));
            let extracted = words(&tools.text(&pdf, page as u32 + 1));
            assert_eq!(extracted, drawn, "{} page {page}", named.name);
            if !drawn.is_empty() {
                with_text.insert(named.name.clone());
            }
        }
        let found = boxes(&tools, &pdf, scenes.len());
        let face = |hash: &str| GlyphOutlines::new(engine.face_data(hash).unwrap()).unwrap();
        let reference_sources = reference::Sources {
            document,
            store: None,
            face: &face,
        };
        for (page, (scene, found)) in scenes.iter().zip(&found).enumerate() {
            let bleed = scene.bleed_box();
            let (width, height) = (points(bleed.width), points(bleed.height));
            let trim = [
                points(scene.bleed),
                points(scene.bleed),
                points(scene.bleed + scene.size.width),
                points(scene.bleed + scene.size.height),
            ];
            for (name, corners, expected) in [
                ("media", found.media, [0.0, 0.0, width, height]),
                ("bleed", found.bleed, [0.0, 0.0, width, height]),
                ("trim", found.trim, trim),
            ] {
                for (corner, want) in corners.iter().zip(expected) {
                    assert!(
                        (corner - want).abs() <= 0.006,
                        "{} page {page}: the {name} box is {corners:?}, not {expected:?}",
                        named.name
                    );
                }
            }
            let (width, height) = pixels(scene);
            let poppler = tools.render_rgb_sized(&pdf, page as u32 + 1, width, height);
            let reference = reference::render(scene, &reference_sources, width, height);
            let comparison = Comparison::of(&poppler, &reference);
            if !comparison.within_tolerance() {
                reference
                    .save_png(folder.join(format!("{}-{page}-reference.png", named.name)))
                    .unwrap();
                failures.push(format!("{} page {page}: {comparison:?}", named.name));
            }
            pages += 1;
        }
    }
    assert_eq!(
        pages, 25,
        "the corpus's 18 pages and the valid documents' 7"
    );
    // The documents with text in outline faces, `resources` in its frame
    // that mixes them with the bitmap face (story E4-51).
    for name in [
        "text",
        "resources",
        "leaflet-a5",
        "price-tags-batch",
        "sticker-print-and-cut",
    ] {
        assert!(with_text.contains(name), "{name}: {with_text:?}");
    }
    assert!(
        failures.is_empty(),
        "poppler's render is not within tolerance of the reference (renders in {}): {failures:#?}",
        folder.display()
    );
}

/// The colour of a render at 10 pixels a millimetre (254 dpi) at (`x`,
/// `y`) millimetres from the top left of its media box: the pixel there.
fn colour_at(render: &Rgb, x: f64, y: f64) -> [u8; 3] {
    render.at((x * 10.0) as u32, (y * 10.0) as u32)
}

/// Acceptance criterion 3: in the `groups` golden, `outer-rect` (black at
/// 800) and `inner-ellipse` (black at 240) each darken what is below them
/// once, as story E4-18's render is to composite them (E4-04, decision 9),
/// so where they overlap the page is white times 0.2 times 0.76.
#[test]
fn the_groups_golden_composites_each_translucent_element_once_where_they_overlap() {
    let test = "the_groups_golden_composites_each_translucent_element_once_where_they_overlap";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let named = named("groups");
    let engine = RefCell::new(TextEngine::new());
    let scenes = scenes(&named.document, &engine);
    let bytes = write_pdf(
        &scenes,
        &PdfSources::new(&named.document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "groups.pdf", &bytes);
    let render = tools.render_rgb(&pdf, 1, 254);
    // `outer-rect` spans (2, 2) to (14, 10) mm, `inner-ellipse` the ellipse
    // in (4, 4) to (12, 10) mm.
    let white = 255.0;
    for (x, y, expected) in [
        (3.0, 3.0, white * 0.2),
        (8.0, 7.0, white * 0.2 * 0.76),
        (20.0, 20.0, white),
    ] {
        let colour = colour_at(&render, x, y);
        for channel in colour {
            assert!(
                (f64::from(channel) - expected).abs() <= 2.0,
                "({x}, {y}) mm is {colour:?}, not {expected:.1}"
            );
        }
    }
}

/// A resource of `bytes`, as a document writes it.
fn resource(bytes: &[u8], media_type: &str) -> Value {
    json!({
        "sha256": sha256_hex(bytes),
        "name": "resource",
        "mediaType": media_type,
        "byteLength": bytes.len(),
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// A validated document of one page `size` µm square with `elements` and
/// `resources`, and a PDF profile `o`.
fn document(size: i64, elements: Value, resources: Vec<Value>) -> StudioDocument {
    let value = json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "pdf-pages",
        "title": "PDF pages",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
        "resources": resources,
        "pages": [{"id": "p", "size": {"width": size, "height": size}, "elements": elements}]
    });
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// The scene of page `p` of `document` through its profile `o`.
fn scene(document: &StudioDocument) -> PageScene {
    build_page_by_id(document, "p", "o", &SceneOptions::default()).unwrap()
}

/// An RGBA PNG `width` by `height`, each pixel from `pixel`.
fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(pixel(x, y)));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

/// An RGB JPEG `width` by `height` of stripes.
fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_fn(width, height, |x, _| {
        image::Rgb([(x * 37 % 256) as u8, 90, 200])
    });
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

/// An image element of the resource `hash` in the box `transform`, x, y,
/// width and height in micrometres, with the fields of `extra`.
fn image_element(id: &str, hash: &str, transform: [i64; 4], extra: Value) -> Value {
    let mut element = json!({
        "id": id,
        "type": "image",
        "transform": {
            "x": transform[0], "y": transform[1], "width": transform[2], "height": transform[3]
        },
        "resource": hash,
    });
    for (key, value) in extra.as_object().unwrap() {
        element[key] = value.clone();
    }
    element
}

/// Acceptance criterion 3, on a shape: a translucent rectangle filled red
/// and outlined blue, its outline inside its box over its fill, is drawn as
/// one and composited once, so its outline is blue at half over white, and
/// not over its own fill.
#[test]
fn a_translucent_shape_s_outline_does_not_darken_its_fill() {
    let test = "a_translucent_shape_s_outline_does_not_darken_its_fill";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let shape = json!({
        "id": "r",
        "type": "rectangle",
        "opacity": 500,
        "transform": {"x": 2000, "y": 2000, "width": 16000, "height": 16000},
        "fill": {"type": "solid", "color": "#FF0000"},
        "stroke": {"paint": {"type": "solid", "color": "#0000FF"}, "width": 4000}
    });
    let document = document(20000, json!([shape]), Vec::new());
    let bytes = write_pdf(
        &[scene(&document)],
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "shape.pdf", &bytes);
    let render = tools.render_rgb(&pdf, 1, 254);
    // The outline runs 4 mm wide inside the box, from 2 to 6 mm; the fill
    // shows from 6 to 14 mm.
    for (x, y, expected) in [(4.0, 10.0, [127, 127, 255]), (10.0, 10.0, [255, 127, 127])] {
        let colour = colour_at(&render, x, y);
        assert!(
            distance(colour, expected) <= 2,
            "({x}, {y}) mm is {colour:?}, not {expected:?}"
        );
    }
}

/// Acceptance criterion 2: a placed SVG adds no image but those it embeds.
/// The corpus's placed SVGs (`common`, `elements`) add none: each page lists
/// as many images as its scene draws image items. An SVG that embeds a PNG
/// twice and a JPEG adds those three draws, of two images.
#[test]
fn a_placed_svg_adds_no_image_but_those_it_embeds() {
    let test = "a_placed_svg_adds_no_image_but_those_it_embeds";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdfimages]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    for name in ["common", "elements"] {
        let named = named(name);
        let engine = RefCell::new(TextEngine::new());
        let scenes = scenes(&named.document, &engine);
        let bytes = write_pdf(
            &scenes,
            &PdfSources::new(&named.document),
            &PdfOptions::default(),
        )
        .unwrap()
        .bytes;
        let pdf = write(&folder, &format!("{name}.pdf"), &bytes);
        let drawn: usize = scenes.iter().map(|scene| images(&scene.items).len()).sum();
        let listed = listed(&tools, &pdf);
        let listed_images = listed.iter().filter(|row| row.kind == "image").count();
        assert_eq!(listed_images, drawn, "{name}: {listed:?}");
    }
    let pixel = png(4, 2, |x, _| [x as u8 * 60, 0, 0, 255]);
    let photo = jpeg(8, 4);
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <rect x="0" y="0" width="10" height="3" fill="#00ff00"/>
            <image x="1" y="4" width="4" height="2" href="data:image/png;base64,{png}"/>
            <image x="5" y="4" width="4" height="2" href="data:image/png;base64,{png}"/>
            <image x="1" y="7" width="8" height="2" href="data:image/jpeg;base64,{jpeg}"/>
        </svg>"##,
        png = encode(&pixel),
        jpeg = encode(&photo),
    );
    let element = json!({
        "id": "svg",
        "type": "svg",
        "transform": {"x": 1000, "y": 1000, "width": 18000, "height": 18000},
        "resource": sha256_hex(svg.as_bytes()),
    });
    let document = document(
        20000,
        json!([element]),
        vec![resource(svg.as_bytes(), "image/svg+xml")],
    );
    let scene = scene(&document);
    assert_eq!(scene.embedded.len(), 2);
    let bytes = write_pdf(
        std::slice::from_ref(&scene),
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let pdf = write(&folder, "embedding.pdf", &bytes);
    let listed = listed(&tools, &pdf);
    let drawn: Vec<(u32, u32, &str)> = listed
        .iter()
        .map(|row| (row.width, row.height, row.encoding.as_str()))
        .collect();
    assert_eq!(
        drawn,
        [(4, 2, "image"), (4, 2, "image"), (8, 4, "jpeg")],
        "{listed:?}"
    );
    let objects: BTreeSet<u32> = listed.iter().map(|row| row.object).collect();
    assert_eq!(objects.len(), 2, "{listed:?}");
}

/// Acceptance criterion 2: an image drawn on ten pages is embedded once.
/// The `images` golden draws three images seven times; written ten times,
/// its PDF lists 70 draws of three image objects, each the size of its
/// resource, and is far smaller than ten copies of one page.
#[test]
fn an_image_drawn_on_ten_pages_is_embedded_once() {
    let test = "an_image_drawn_on_ten_pages_is_embedded_once";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdfimages]) else {
        return;
    };
    let named = named("images");
    let engine = RefCell::new(TextEngine::new());
    let page = scenes(&named.document, &engine).remove(0);
    let sources = PdfSources::new(&named.document);
    let one = write_pdf(
        std::slice::from_ref(&page),
        &sources,
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let ten = write_pdf(&vec![page.clone(); 10], &sources, &PdfOptions::default())
        .unwrap()
        .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "ten.pdf", &ten);
    let listed = listed(&tools, &pdf);
    let drawn = images(&page.items);
    assert_eq!(drawn.len(), 7);
    assert_eq!(listed.len(), 70, "{listed:?}");
    let mut objects: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
    for row in &listed {
        let previous = objects.insert(row.object, (row.width, row.height));
        assert!(previous.is_none_or(|size| size == (row.width, row.height)));
    }
    let resources: BTreeSet<(u32, u32)> = drawn
        .iter()
        .map(|image| (image.pixels.width, image.pixels.height))
        .collect();
    assert_eq!(objects.len(), 3, "{listed:?}");
    assert_eq!(
        objects.values().copied().collect::<BTreeSet<_>>(),
        resources
    );
    for page in 1..=10 {
        assert_eq!(listed.iter().filter(|row| row.page == page).count(), 7);
    }
    assert!(
        ten.len() < one.len() * 3,
        "ten pages take {} bytes, one {}",
        ten.len(),
        one.len()
    );
}

/// Task 3: a JPEG is passed through, its bytes the DCT stream `pdfimages
/// -j` gives back; a PNG is compressed without loss, its pixels and its
/// alpha those `pdfimages -png` gives back.
#[test]
fn a_jpeg_keeps_its_bytes_and_a_png_its_pixels() {
    let test = "a_jpeg_keeps_its_bytes_and_a_png_its_pixels";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdfimages]) else {
        return;
    };
    let photo = jpeg(24, 16);
    let picture = png(13, 7, |x, y| {
        [
            (x * 19) as u8,
            (y * 36) as u8,
            (x * y * 3) as u8,
            (x * 20) as u8,
        ]
    });
    let document = document(
        40000,
        json!([
            image_element(
                "jpeg",
                &sha256_hex(&photo),
                [2000, 2000, 24000, 16000],
                json!({})
            ),
            image_element(
                "png",
                &sha256_hex(&picture),
                [2000, 20000, 26000, 14000],
                json!({})
            ),
        ]),
        vec![
            resource(&photo, "image/jpeg"),
            resource(&picture, "image/png"),
        ],
    );
    let bytes = write_pdf(
        &[scene(&document)],
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "images.pdf", &bytes);
    let listed = listed(&tools, &pdf);
    let kinds: Vec<(&str, &str, u32, u32)> = listed
        .iter()
        .map(|row| {
            (
                row.kind.as_str(),
                row.encoding.as_str(),
                row.width,
                row.height,
            )
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("image", "jpeg", 24, 16),
            ("image", "image", 13, 7),
            ("smask", "image", 13, 7)
        ]
    );
    let root = folder.join("out");
    tools.run(
        Tool::Pdfimages,
        [
            "-j".into(),
            "-png".into(),
            pdf.display().to_string(),
            root.display().to_string(),
        ],
    );
    let read = |index: u32, suffix: &str| {
        fs::read(folder.join(format!("out-{index:03}.{suffix}"))).unwrap()
    };
    assert_eq!(read(0, "jpg"), photo, "the JPEG's bytes");
    let colour = image::load_from_memory(&read(1, "png")).unwrap().to_rgb8();
    let alpha = image::load_from_memory(&read(2, "png")).unwrap().to_luma8();
    let decoded = decode_image(&picture).unwrap();
    for y in 0..7 {
        for x in 0..13 {
            let at = 4 * (y * 13 + x) as usize;
            let [red, green, blue] = colour.get_pixel(x, y).0;
            assert_eq!(
                [red, green, blue, alpha.get_pixel(x, y).0[0]],
                decoded.rgba[at..at + 4],
                "({x}, {y})"
            );
        }
    }
}

/// Task 3: an image is drawn whole and clipped to its crop. A PNG of 8 by
/// 8 pixels, each its own colour, cropped to its middle 4 by 4 and
/// stretched over a 20 mm square, is embedded whole, and poppler draws, at
/// 10 pixels a millimetre (12.5 to an image pixel, which it does not
/// smooth), each of the 16 cropped pixels in its 5 mm cell and nothing of
/// the others.
#[test]
fn an_image_is_drawn_whole_and_clipped_to_its_crop() {
    let test = "an_image_is_drawn_whole_and_clipped_to_its_crop";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdfimages, Tool::Pdftoppm]) else {
        return;
    };
    let colour = |x: u32, y: u32| [(x * 32) as u8, (y * 32) as u8, 128, 255];
    let picture = png(8, 8, colour);
    let document = document(
        30000,
        json!([image_element(
            "crop",
            &sha256_hex(&picture),
            [5000, 5000, 20000, 20000],
            json!({"fit": "stretch", "crop": {"x": 250, "y": 250, "width": 500, "height": 500}}),
        )]),
        vec![resource(&picture, "image/png")],
    );
    let scene = scene(&document);
    let bytes = write_pdf(
        std::slice::from_ref(&scene),
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "crop.pdf", &bytes);
    let listed = listed(&tools, &pdf);
    assert_eq!(listed.len(), 1);
    assert_eq!((listed[0].width, listed[0].height), (8, 8));
    let render = tools.render_rgb(&pdf, 1, 254);
    for row in 0..4 {
        for column in 0..4 {
            let (x, y) = (7.5 + 5.0 * f64::from(column), 7.5 + 5.0 * f64::from(row));
            let [red, green, blue, _] = colour(column + 2, row + 2);
            let drawn = colour_at(&render, x, y);
            assert!(
                distance(drawn, [red, green, blue]) <= 1,
                "cell ({column}, {row}) at ({x}, {y}) mm is {drawn:?}"
            );
        }
    }
    // Outside the crop's 20 mm, white.
    for (x, y) in [(4.5, 15.0), (25.5, 15.0), (15.0, 4.5), (15.0, 25.5)] {
        assert_eq!(colour_at(&render, x, y), [255, 255, 255], "({x}, {y}) mm");
    }
}

/// Task 3, on one side at a time: an image cropped to its left half
/// overflows its box to the right only, and one cropped to its top half
/// overflows it below only; each is clipped there, and drawn whole inside.
#[test]
fn an_image_cropped_on_one_side_is_clipped_on_that_side() {
    let test = "an_image_cropped_on_one_side_is_clipped_on_that_side";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let colour = |x: u32, y: u32| [(x * 32) as u8, (y * 32) as u8, 200, 255];
    let picture = png(8, 8, colour);
    let hash = sha256_hex(&picture);
    let document = document(
        40000,
        json!([
            image_element(
                "left-half",
                &hash,
                [2000, 2000, 16000, 16000],
                json!({"fit": "stretch", "crop": {"x": 0, "y": 0, "width": 500, "height": 1000}}),
            ),
            image_element(
                "top-half",
                &hash,
                [22000, 2000, 16000, 16000],
                json!({"fit": "stretch", "crop": {"x": 0, "y": 0, "width": 1000, "height": 500}}),
            ),
        ]),
        vec![resource(&picture, "image/png")],
    );
    let bytes = write_pdf(
        &[scene(&document)],
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "one-side.pdf", &bytes);
    let render = tools.render_rgb(&pdf, 1, 254);
    let pixel = |x: u32, y: u32| {
        let [red, green, blue, _] = colour(x, y);
        [red, green, blue]
    };
    // The left half: four image pixels across, 4 mm each, and eight down,
    // 2 mm each; the right half would follow from 18 mm.
    for (x, y, expected) in [
        (3.0, 3.0, pixel(0, 0)),
        (17.0, 17.0, pixel(3, 7)),
        (19.0, 10.0, [255, 255, 255]),
        (21.0, 10.0, [255, 255, 255]),
    ] {
        let drawn = colour_at(&render, x, y);
        assert!(distance(drawn, expected) <= 1, "({x}, {y}) mm is {drawn:?}");
    }
    // The top half: eight across, 2 mm each, and four down, 4 mm each;
    // the bottom half would follow from 18 mm.
    for (x, y, expected) in [
        (23.0, 3.0, pixel(0, 0)),
        (37.0, 17.0, pixel(7, 3)),
        (30.0, 19.0, [255, 255, 255]),
        (30.0, 25.0, [255, 255, 255]),
    ] {
        let drawn = colour_at(&render, x, y);
        assert!(distance(drawn, expected) <= 1, "({x}, {y}) mm is {drawn:?}");
    }
}

/// Task 3, where the crop's target is not the element's box: an image
/// contained in a square box is clipped to its target, narrower or shorter
/// than the box, where it overflows it, and an image covering a box is
/// clipped to the box, inside its target.
#[test]
fn an_image_is_clipped_to_its_target_or_its_box_whichever_is_inside() {
    let test = "an_image_is_clipped_to_its_target_or_its_box_whichever_is_inside";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let colour = |x: u32, y: u32| [(x * 32) as u8, (y * 32) as u8, 200, 255];
    let picture = png(8, 8, colour);
    let hash = sha256_hex(&picture);
    let left_half = json!({"x": 0, "y": 0, "width": 500, "height": 1000});
    let top_half = json!({"x": 0, "y": 0, "width": 1000, "height": 500});
    let document = document(
        40000,
        json!([
            image_element(
                "contain-left-half",
                &hash,
                [2000, 2000, 16000, 16000],
                json!({"fit": "contain", "crop": left_half}),
            ),
            image_element(
                "contain-top-half",
                &hash,
                [22000, 2000, 16000, 16000],
                json!({"fit": "contain", "crop": top_half}),
            ),
            image_element(
                "cover-top-half",
                &hash,
                [2000, 22000, 12000, 12000],
                json!({"fit": "cover", "crop": top_half}),
            ),
        ]),
        vec![resource(&picture, "image/png")],
    );
    let bytes = write_pdf(
        &[scene(&document)],
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "targets.pdf", &bytes);
    let render = tools.render_rgb(&pdf, 1, 254);
    let pixel = |x: u32, y: u32| {
        let [red, green, blue, _] = colour(x, y);
        [red, green, blue]
    };
    let white = [255, 255, 255];
    for (x, y, expected) in [
        // The left half contained: its target 8 mm wide from 6 mm, 2 mm an
        // image pixel; the right half would follow from 14 mm.
        (11.0, 11.0, pixel(2, 4)),
        (4.0, 10.0, white),
        (15.0, 10.0, white),
        (17.0, 10.0, white),
        (19.0, 10.0, white),
        // The top half contained: its target 8 mm high from 6 mm; the
        // bottom half would follow from 14 mm.
        (31.0, 11.0, pixel(4, 2)),
        (30.0, 4.0, white),
        (30.0, 15.0, white),
        (30.0, 17.0, white),
        (30.0, 19.0, white),
        // The top half covering a 12 mm box: its target 24 mm wide from
        // -4 mm, 3 mm an image pixel, clipped to the box from 2 to 14 mm.
        (9.5, 28.5, pixel(4, 2)),
        (2.5, 28.5, pixel(2, 2)),
        (13.5, 28.5, pixel(5, 2)),
        (1.0, 28.5, white),
        (15.0, 28.5, white),
        (17.0, 28.5, white),
        (19.0, 28.5, white),
    ] {
        let drawn = colour_at(&render, x, y);
        assert!(distance(drawn, expected) <= 1, "({x}, {y}) mm is {drawn:?}");
    }
}

/// A shape item: a rectangle `side` square at (`x`, `y`) filled with
/// `paint`, at `alpha`.
fn square(x: f64, y: f64, side: f64, paint: Value, alpha: u16) -> Value {
    json!({
        "type": "shape",
        "bounds": {"x": x, "y": y, "width": side, "height": side},
        "geometry": {"kind": "rect", "radius": 0.0},
        "fill": paint,
        "alpha": alpha
    })
}

/// A hand-written scene of what no golden draws: a group turned by 30
/// degrees and clipped to the union of two rectangles, one clipped to the
/// intersection of a rectangle and an even-odd path, an image group's
/// matrix, a placed SVG's own opacity inside a translucent element, radial
/// gradients with a focus that repeat and reflect over several periods, in
/// a fill and in an outline, a linear one that repeats, dashes with an
/// offset, one clipped to the union of a rectangle and an even-odd path
/// with a hole, and a background in a bleed.
fn exotic_scene() -> PageScene {
    let solid = |colour: &str| json!({"type": "solid", "colour": colour});
    let point = |x: f64, y: f64| json!({"x": x, "y": y});
    let stops = json!([
        {"offset": 0, "colour": "#ff0000"},
        {"offset": 500, "colour": "#ffff0080"},
        {"offset": 1000, "colour": "#0000ff"}
    ]);
    let radial = |x: f64, y: f64, spread: &str| {
        json!({
            "type": "elliptical", "centre": point(x, y),
            "radiusX": point(3000.0, 1000.0), "radiusY": point(-500.0, 2000.0),
            "focus": point(x + 600.0, y + 300.0), "stops": stops, "spread": spread
        })
    };
    let rect_clip = |x: f64, y: f64, width: f64, height: f64| json!({"kind": "rect", "x": x, "y": y, "width": width, "height": height});
    let scene = json!({
        "size": {"width": 80000.0, "height": 60000.0},
        "trim": {"shape": "rectangle", "cornerRadius": 0.0},
        "bleed": 2000.0,
        "background": solid("#f0f0e0"),
        "items": [
            {
                "type": "group", "element": 0,
                "transform": {
                    "kind": "rotate", "millidegrees": 30000, "centre": point(15000.0, 15000.0)
                },
                "clip": {"kind": "union", "clips": [
                    rect_clip(5000.0, 5000.0, 10000.0, 8000.0),
                    rect_clip(12000.0, 14000.0, 12000.0, 9000.0)
                ]},
                "items": [square(2000.0, 2000.0, 26000.0, solid("#208020"), 1000)]
            },
            {
                "type": "group", "element": 1,
                "clip": {"kind": "intersection", "clips": [
                    rect_clip(32000.0, 4000.0, 20000.0, 20000.0),
                    {"kind": "path", "fillRule": "evenodd", "commands": [
                        {"M": point(30000.0, 2000.0)}, {"L": point(50000.0, 2000.0)},
                        {"L": point(50000.0, 22000.0)}, {"L": point(30000.0, 22000.0)}, "Z",
                        {"M": point(36000.0, 8000.0)}, {"L": point(44000.0, 8000.0)},
                        {"L": point(44000.0, 16000.0)}, {"L": point(36000.0, 16000.0)}, "Z"
                    ]}
                ]},
                "items": [square(28000.0, 0.0, 30000.0, solid("#a03060"), 1000)]
            },
            {
                "type": "group", "element": 2,
                "items": [{
                    "type": "group",
                    "transform": {
                        "kind": "matrix", "a": 0.8, "b": 0.6, "c": -0.6, "d": 0.8,
                        "e": 64000.0, "f": 2000.0
                    },
                    "items": [square(0.0, 0.0, 12000.0, solid("#3050c0"), 1000)]
                }]
            },
            {
                "type": "group", "element": 3,
                "items": [
                    square(4000.0, 32000.0, 20000.0, solid("#000000"), 600),
                    {
                        "type": "group", "opacity": 400,
                        "items": [{
                            "type": "shape",
                            "bounds": {"x": 8000.0, "y": 36000.0, "width": 12000.0, "height": 12000.0},
                            "geometry": {"kind": "ellipse"}, "fill": solid("#ffcc00"),
                            "stroke": {
                                "paint": solid("#00ffff"), "width": 2000.0,
                                "cap": "butt", "join": "miter"
                            },
                            "alpha": 600
                        }]
                    }
                ]
            },
            {
                "type": "group", "element": 4,
                "items": [square(28000.0, 34000.0, 16000.0, radial(36000.0, 42000.0, "repeat"), 1000)]
            },
            {
                "type": "group", "element": 5,
                "items": [square(48000.0, 34000.0, 16000.0, radial(56000.0, 42000.0, "reflect"), 1000)]
            },
            {
                "type": "group", "element": 6,
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 66000.0, "y": 24000.0, "width": 12000.0, "height": 16000.0},
                    "geometry": {"kind": "rect", "radius": 0.0},
                    "fill": {
                        "type": "axial", "start": point(68000.0, 26000.0),
                        "end": point(71000.0, 28000.0), "stops": stops, "spread": "repeat"
                    },
                    "stroke": {
                        "paint": solid("#202020"), "width": 600.0, "dash": [2000.0, 1000.0, 500.0],
                        "dashOffset": 700.0, "cap": "round", "join": "round"
                    },
                    "alpha": 1000
                }]
            },
            {
                "type": "group", "element": 7,
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 69000.0, "y": 46000.0, "width": 7000.0, "height": 7000.0},
                    "geometry": {"kind": "rect", "radius": 0.0},
                    "stroke": {
                        "paint": {
                            "type": "elliptical", "centre": point(75000.0, 52000.0),
                            "radiusX": point(1500.0, 0.0), "radiusY": point(0.0, 1200.0),
                            "focus": point(75500.0, 52300.0), "stops": stops, "spread": "repeat"
                        },
                        "width": 3000.0, "cap": "butt", "join": "miter"
                    },
                    "alpha": 1000
                }]
            },
            {
                "type": "group", "element": 8,
                "clip": {"kind": "union", "clips": [
                    {"kind": "path", "fillRule": "evenodd", "commands": [
                        {"M": point(28000.0, 52000.0)}, {"L": point(37000.0, 52000.0)},
                        {"L": point(37000.0, 59000.0)}, {"L": point(28000.0, 59000.0)}, "Z",
                        {"M": point(30000.0, 54000.0)}, {"L": point(35000.0, 54000.0)},
                        {"L": point(35000.0, 57000.0)}, {"L": point(30000.0, 57000.0)}, "Z"
                    ]},
                    rect_clip(39000.0, 53000.0, 4000.0, 5000.0)
                ]},
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 26000.0, "y": 51000.0, "width": 19000.0, "height": 9000.0},
                    "geometry": {"kind": "rect", "radius": 0.0},
                    "fill": solid("#2050a0"),
                    "alpha": 1000
                }]
            }
        ]
    });
    PageScene::from_json(&scene.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

/// The box of each element of [`exotic_scene`] that paints with a
/// gradient or is clipped to a union, in micrometres on the page, its
/// outline included: each is compared on its own, within the tolerance
/// but for the share, which its gradient's periods fill on their own and
/// in which an error in one would be lost on the page.
const EXOTIC_BOXES: [(&str, [f64; 4]); 5] = [
    ("radial repeat", [28_000.0, 34_000.0, 44_000.0, 50_000.0]),
    ("radial reflect", [48_000.0, 34_000.0, 64_000.0, 50_000.0]),
    ("linear repeat", [65_500.0, 23_500.0, 78_500.0, 40_500.0]),
    ("radial outline", [67_500.0, 44_500.0, 77_500.0, 54_500.0]),
    (
        "union with a hole",
        [26_000.0, 51_000.0, 45_000.0, 60_000.0],
    ),
];

/// Pixels per micrometre of the renders of [`exotic_scene`] that its
/// radial gradients' later periods are compared in: 20 a millimetre, some
/// 25 pixels to a period of the smallest.
const FINE_SCALE: f64 = 0.02;

/// A radial gradient of [`exotic_scene`] that repeats or reflects, as its
/// paint gives it, in micrometres on the page, and where it paints.
struct Radial {
    name: &'static str,
    centre: (f64, f64),
    radius_x: (f64, f64),
    radius_y: (f64, f64),
    focus: (f64, f64),
    /// Whether a point of the page lies inside what it paints, at least
    /// `margin` from each edge.
    paints: fn(f64, f64, f64) -> bool,
}

impl Radial {
    /// The gradient's `t` at a point of the page: in the coordinates of its
    /// circle, the unit circle about 0 with the focus at `f`, the point `q`
    /// lies on the circle of radius `t` about `f - t f`, so
    /// `|q - f + t f| = t`.
    fn t(&self, x: f64, y: f64) -> f64 {
        let (rx, ry) = (self.radius_x, self.radius_y);
        let determinant = rx.0 * ry.1 - ry.0 * rx.1;
        let unit = |x: f64, y: f64| {
            let (dx, dy) = (x - self.centre.0, y - self.centre.1);
            (
                (ry.1 * dx - ry.0 * dy) / determinant,
                (rx.0 * dy - rx.1 * dx) / determinant,
            )
        };
        let f = unit(self.focus.0, self.focus.1);
        let q = unit(x, y);
        let d = (q.0 - f.0, q.1 - f.1);
        let along = d.0 * f.0 + d.1 * f.1;
        let inside = 1.0 - (f.0 * f.0 + f.1 * f.1);
        (along + (along * along + (d.0 * d.0 + d.1 * d.1) * inside).sqrt()) / inside
    }
}

/// The radial gradients of [`exotic_scene`] that repeat or reflect:
/// elements 4, 5 and 7.
fn exotic_radials() -> [Radial; 3] {
    [
        Radial {
            name: "radial repeat",
            centre: (36_000.0, 42_000.0),
            radius_x: (3_000.0, 1_000.0),
            radius_y: (-500.0, 2_000.0),
            focus: (36_600.0, 42_300.0),
            paints: |x, y, margin| {
                x >= 28_000.0 + margin
                    && x <= 44_000.0 - margin
                    && y >= 34_000.0 + margin
                    && y <= 50_000.0 - margin
            },
        },
        Radial {
            name: "radial reflect",
            centre: (56_000.0, 42_000.0),
            radius_x: (3_000.0, 1_000.0),
            radius_y: (-500.0, 2_000.0),
            focus: (56_600.0, 42_300.0),
            paints: |x, y, margin| {
                x >= 48_000.0 + margin
                    && x <= 64_000.0 - margin
                    && y >= 34_000.0 + margin
                    && y <= 50_000.0 - margin
            },
        },
        Radial {
            name: "radial outline",
            centre: (75_000.0, 52_000.0),
            radius_x: (1_500.0, 0.0),
            radius_y: (0.0, 1_200.0),
            focus: (75_500.0, 52_300.0),
            // The rectangle's outline, 3,000 wide inside its box.
            paints: |x, y, margin| {
                let outer = x >= 69_000.0 + margin
                    && x <= 76_000.0 - margin
                    && y >= 46_000.0 + margin
                    && y <= 53_000.0 - margin;
                let hole = x >= 72_000.0 - margin
                    && x <= 73_000.0 + margin
                    && y >= 49_000.0 - margin
                    && y <= 50_000.0 + margin;
                outer && !hole
            },
        },
    ]
}

/// Where poppler's fine render of [`exotic_scene`] differs from the
/// reference's in the later periods of its radial gradients: at the centre
/// of each pixel 2 or more periods out, `t` at least 2, and away from the
/// ends of its period, each pixel held to the nearest of the other
/// render's 3 by 3 about it, both ways, within [`FLAT_TOLERANCE`] times 4.
/// A period counted wrong or a focus moved puts the stops elsewhere there,
/// which the comparison of the whole box, averaged over 1.25 mm, can miss.
fn later_periods(poppler: &Rgb, reference: &Pixmap, bleed: f64) -> Vec<String> {
    let (width, height) = (reference.width(), reference.height());
    assert_eq!((poppler.width, poppler.height), (width, height));
    let nearest = |x: u32, y: u32, from_poppler: bool| {
        let colour = if from_poppler {
            poppler.at(x, y)
        } else {
            reference_at(reference, x, y)
        };
        (y - 1..=y + 1)
            .flat_map(|ny| (x - 1..=x + 1).map(move |nx| (nx, ny)))
            .map(|(nx, ny)| {
                let other = if from_poppler {
                    reference_at(reference, nx, ny)
                } else {
                    poppler.at(nx, ny)
                };
                distance(colour, other)
            })
            .min()
            .unwrap()
    };
    let margin = 3.0 / FINE_SCALE;
    let mut failures = Vec::new();
    for radial in exotic_radials() {
        let (mut sampled, mut worst) = (0, (0, (0, 0)));
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                let page = |pixel: u32| (f64::from(pixel) + 0.5) / FINE_SCALE - bleed;
                let (px, py) = (page(x), page(y));
                if !(radial.paints)(px, py, margin) {
                    continue;
                }
                let t = radial.t(px, py);
                let offset = t.fract();
                if t < 2.0 || !(0.1..=0.9).contains(&offset) {
                    continue;
                }
                sampled += 1;
                let difference = nearest(x, y, true).max(nearest(x, y, false));
                if difference > worst.0 {
                    worst = (difference, (x, y));
                }
            }
        }
        if sampled < 1_000 || worst.0 > 4 * FLAT_TOLERANCE {
            failures.push(format!(
                "{}: {sampled} pixels 2 or more periods out, at worst {} at {:?}",
                radial.name, worst.0, worst.1
            ));
        }
    }
    failures
}

/// Task 2 on what no golden draws: union and intersection clips under a
/// rotation, an image group's matrix, a placed SVG's opacity inside its
/// element's, radial gradients with a focus that repeat and reflect (drawn
/// as their stops laid out again, as PDF's radial shadings only pad), in a
/// fill and in an outline, a linear one that repeats, round dashes with an
/// offset, a union of clips with an even-odd path, and a background in the
/// bleed: poppler draws them as the reference does, within [`Comparison`]'s
/// tolerance on the page and but for the share in each box of
/// [`EXOTIC_BOXES`], and at 20 pixels a millimetre in the later periods of
/// the radial gradients ([`later_periods`]).
#[test]
fn clips_transforms_and_paints_no_golden_draws_draw_as_the_reference_draws_them() {
    let test = "clips_transforms_and_paints_no_golden_draws_draw_as_the_reference_draws_them";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm, Tool::Qpdf]) else {
        return;
    };
    let scene = exotic_scene();
    let document = document(20000, json!([]), Vec::new());
    let bytes = write_pdf(
        std::slice::from_ref(&scene),
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "exotic.pdf", &bytes);
    let check = tools.run_text(Tool::Qpdf, ["--check".into(), pdf.display().to_string()]);
    assert!(
        check.contains("No syntax or stream encoding errors found"),
        "{check}"
    );
    let face = |_: &str| -> GlyphOutlines { unreachable!("the scene has no glyph run") };
    let sources = reference::Sources {
        document: &document,
        store: None,
        face: &face,
    };
    let (width, height) = pixels(&scene);
    let poppler = tools.render_rgb_sized(&pdf, 1, width, height);
    let reference = reference::render(&scene, &sources, width, height);
    reference
        .save_png(folder.join("exotic-reference.png"))
        .unwrap();
    let mut failures = Vec::new();
    let comparison = Comparison::of(&poppler, &reference);
    if !comparison.within_tolerance() {
        failures.push(format!("the page: {comparison:?}"));
    }
    for (name, [left, top, right, bottom]) in EXOTIC_BOXES {
        let pixel = |micrometres: f64| ((micrometres + scene.bleed) * SCALE).round() as u32;
        let region = [pixel(left), pixel(top), pixel(right), pixel(bottom)];
        let comparison = Comparison::within(&poppler, &reference, region);
        if !comparison.within_tolerance_in_a_box() {
            failures.push(format!("{name}: {comparison:?}"));
        }
    }
    let bleed = scene.bleed_box();
    let (fine_width, fine_height) = (
        (bleed.width * FINE_SCALE).round() as u32,
        (bleed.height * FINE_SCALE).round() as u32,
    );
    let fine_poppler = tools.render_rgb_sized(&pdf, 1, fine_width, fine_height);
    let fine_reference = reference::render(&scene, &sources, fine_width, fine_height);
    failures.extend(later_periods(&fine_poppler, &fine_reference, scene.bleed));
    assert!(
        failures.is_empty(),
        "{failures:#?} (renders in {})",
        folder.display()
    );
}

/// Task 5: the same pages give the same bytes; no creation date is written
/// unless one is given, and the document's id is a hash of its content.
#[test]
fn the_same_pages_give_the_same_bytes_and_a_date_only_when_given() {
    let test = "the_same_pages_give_the_same_bytes_and_a_date_only_when_given";
    let Some(tools) = PdfTools::find(test, &[Tool::Pdfinfo]) else {
        return;
    };
    let named = named("text");
    let engine = RefCell::new(TextEngine::new());
    let scenes = scenes(&named.document, &engine);
    let sources = PdfSources::new(&named.document);
    let first = write_pdf(&scenes, &sources, &PdfOptions::default())
        .unwrap()
        .bytes;
    let second = write_pdf(&scenes, &sources, &PdfOptions::default())
        .unwrap()
        .bytes;
    assert_eq!(first, second);
    let id = |bytes: &[u8]| {
        let text = String::from_utf8_lossy(bytes).into_owned();
        let start = text.rfind("/ID[").expect("an /ID in the trailer");
        let end = start + text[start..].find(']').unwrap();
        text[start..end].to_owned()
    };
    let other = write_pdf(&[exotic_scene()], &sources, &PdfOptions::default())
        .unwrap()
        .bytes;
    assert_ne!(id(&first), id(&other));
    let created = PdfOptions {
        created: Some(PdfDate {
            year: 2026,
            month: 12,
            day: 29,
            hour: 14,
            minute: 5,
            second: 9,
        }),
    };
    let dated = write_pdf(&scenes, &sources, &created).unwrap().bytes;
    assert_eq!(dated, write_pdf(&scenes, &sources, &created).unwrap().bytes);
    let folder = pdf_support::scratch(test);
    let info = |name: &str, bytes: &[u8]| {
        let pdf = write(&folder, name, bytes);
        tools.run_text(
            Tool::Pdfinfo,
            ["-isodates".into(), pdf.display().to_string()],
        )
    };
    let undated = info("undated.pdf", &first);
    assert!(!undated.contains("CreationDate"), "{undated}");
    assert!(!String::from_utf8_lossy(&first).contains("CreateDate"));
    let dated = info("dated.pdf", &dated);
    assert!(
        dated.lines().any(|line| line
            .split_whitespace()
            .eq(["CreationDate:", "2026-12-29T14:05:09Z"])),
        "{dated}"
    );
}

/// A page whose image's bytes are missing, or not an image, or whose size
/// is no page's, is refused with its index and leaves nothing behind: the
/// writer takes the next page. A PDF of no page is refused, and an image
/// whose pixels do not decode is found when the document is written, on
/// the page that first drew it.
#[test]
fn a_page_that_cannot_be_drawn_is_refused_and_the_writer_goes_on() {
    let picture = png(2, 2, |_, _| [0, 0, 0, 255]);
    let hash = sha256_hex(&picture);
    let element = image_element("i", &hash, [1000, 1000, 8000, 8000], json!({}));
    let whole = document(
        10000,
        json!([element]),
        vec![resource(&picture, "image/png")],
    );
    let page = scene(&whole);
    let with_data = |data: Option<String>| -> StudioDocument {
        let mut value = serde_json::to_value(&whole).unwrap();
        let resource = value["resources"][0].as_object_mut().unwrap();
        match data {
            Some(data) => resource.insert("dataBase64".into(), json!(data)),
            None => resource.remove("dataBase64"),
        };
        serde_json::from_value(value).unwrap()
    };
    let without_bytes = with_data(None);
    let not_png = with_data(Some("bm90IGEgUE5H".to_owned()));

    let mut writer = PdfWriter::new(&PdfOptions::default());
    let missing = writer
        .add_page(&page, &PdfSources::new(&without_bytes))
        .unwrap_err();
    assert_eq!(
        (missing.code, missing.page),
        (PdfErrorCode::ResourceMissing, Some(0))
    );
    let unread = writer
        .add_page(&page, &PdfSources::new(&not_png))
        .unwrap_err();
    assert_eq!(
        (unread.code, unread.page),
        (PdfErrorCode::Resource, Some(0))
    );
    assert_eq!(unread.code.as_str(), "pdf.resource");
    let mut flat = page.clone();
    flat.size.height = 0.0;
    let size = writer
        .add_page(&flat, &PdfSources::new(&whole))
        .unwrap_err();
    assert_eq!((size.code, size.page), (PdfErrorCode::PageSize, Some(0)));
    assert_eq!(writer.pages(), 0);
    writer.add_page(&page, &PdfSources::new(&whole)).unwrap();
    writer.add_page(&page, &PdfSources::new(&whole)).unwrap();
    assert_eq!(writer.pages(), 2);
    let file = writer.finish().unwrap();
    assert!(file.bytes.starts_with(b"%PDF-1.7"));
    assert!(file.notices.is_empty());

    let empty = PdfWriter::new(&PdfOptions::default()).finish().unwrap_err();
    assert_eq!((empty.code, empty.page), (PdfErrorCode::NoPages, None));
    assert_eq!(empty.to_string(), "pdf.no_pages: The PDF has no page.");

    // The last bytes of the image data and their checksum zeroed: its
    // header still reads.
    let mut broken = picture.clone();
    let end = broken.len() - 12;
    broken[end - 8..end].fill(0);
    let corrupt = with_data(Some(
        base64::engine::general_purpose::STANDARD.encode(&broken),
    ));
    let blank = document(10000, json!([]), Vec::new());
    let mut writer = PdfWriter::new(&PdfOptions::default());
    writer
        .add_page(&scene(&blank), &PdfSources::new(&blank))
        .unwrap();
    writer.add_page(&page, &PdfSources::new(&corrupt)).unwrap();
    let error = writer.finish().unwrap_err();
    assert_eq!((error.code, error.page), (PdfErrorCode::Resource, Some(1)));
}
