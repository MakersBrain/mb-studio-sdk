// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-05: the imports of a PDF in v6 terms (`import_pdf`,
//! `import_laposte`), natively.
//!
//! - Criterion 3: the L24A and L16A cases of
//!   `fixtures/pdf-import/records.json`, imported with `import_laposte`, give
//!   the pages, slots, sizes and raster sizes the records hold, and PNGs that
//!   decode to the grey pixels `extract_laposte_pdf` cuts. The editor's slot
//!   image today is those pixels as grey RGBA, encoded by the browser's
//!   `OffscreenCanvas`, whose bytes differ between browsers, so the pixels
//!   are compared, not the bytes. The records' SHA-256s are those of the
//!   WebAssembly module, which the editor runs, and hayro draws a few pixels
//!   otherwise natively, so `wasm-node-equivalence.cjs` and
//!   `browser-equivalence.html` hold the module's PNGs to the records'
//!   SHA-256s, and this test holds the native PNGs to the native pixels.
//! - `import_pdf` gives each page of `normalize_pdf` as an image element of
//!   the page's size over a PNG of its pixels, with an id from the page, and
//!   its content makes a valid v6 document.
//! - The PNG of one page and of one stamp keep their SHA-256s, which are the
//!   module's too, so that a change of the png crate or its settings shows.
//! - Large and hostile PDFs are refused with typed errors, quickly, before
//!   they are rendered past the limits.
//!
//! The v5 functions the imports were lifted from are re-exports of the
//! version-neutral `mb_studio_render::import` now: the tests of
//! `mb_studio_render` (`v5_laposte`, `v5_pdf_import`), `tests/equivalence.rs`
//! and the module's records in the Node and Chromium runs hold them to what
//! they gave before.
#![cfg(feature = "import-pdf")]

use mb_studio_render::import::{ImportedContent, ImportedResource};
use mb_studio_render::model::{self, Container, DocumentLimits};
use mb_studio_render::store::sha256_hex;
use mb_studio_wasm::{StudioError, import_laposte, import_pdf};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const RECORDS: &str = "fixtures/pdf-import/records.json";
const VECTOR_A4: &str = "fixtures/pdf-import/vector-a4.pdf";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = workspace().join(path);
    fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn records() -> Vec<Value> {
    let file: Value = serde_json::from_slice(&read(RECORDS)).unwrap();
    file["cases"].as_array().unwrap().clone()
}

fn number(value: &Value) -> u64 {
    value
        .as_u64()
        .unwrap_or_else(|| panic!("not a number: {value}"))
}

/// The grey pixels of a PNG the imports write, with its width and height:
/// eight-bit grey, with the pixel density of `dpi`, read from its chunks,
/// and decoded by the image crate.
fn decoded(png: &[u8], dpi: u16) -> (u32, u32, Vec<u8>) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let mut chunks = std::collections::BTreeMap::new();
    let mut rest = &png[8..];
    while rest.len() >= 12 {
        let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let kind = String::from_utf8(rest[4..8].to_vec()).unwrap();
        chunks
            .entry(kind)
            .or_insert_with(|| rest[8..8 + length].to_vec());
        rest = &rest[12 + length..];
    }
    let header = &chunks["IHDR"];
    // Eight bits a pixel, grey (colour type 0).
    assert_eq!((header[8], header[9]), (8, 0));
    let ppm = ((u32::from(dpi) * 10_000 + 127) / 254).to_be_bytes();
    assert_eq!(chunks["pHYs"], [&ppm[..], &ppm[..], &[1]].concat());
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap();
    let image::DynamicImage::ImageLuma8(grey) = image else {
        panic!("not grey: {:?}", image.color());
    };
    let (width, height) = grey.dimensions();
    (width, height, grey.into_raw())
}

/// The resource of an import: a PNG, its length and its SHA-256, without a
/// name or data.
fn check_resource(imported: &ImportedResource) {
    let resource = serde_json::to_value(&imported.resource).unwrap();
    assert_eq!(
        resource,
        json!({
            "byteLength": imported.bytes.len(),
            "mediaType": "image/png",
            "sha256": sha256_hex(&imported.bytes),
        })
    );
}

/// The fields of a record's raster, without the SHA-256 of its pixels:
/// page, slot, size in micrometres and size in pixels.
fn fields(raster: &Value) -> (u64, Option<u64>, u64, u64, u64, u64) {
    (
        number(&raster["sourcePage"]),
        raster.get("slot").map(number),
        number(&raster["widthUm"]),
        number(&raster["heightUm"]),
        number(&raster["rasterWidth"]),
        number(&raster["rasterHeight"]),
    )
}

/// Criterion 3 of story E3-05.
#[test]
fn the_laposte_stamps_of_the_records_decode_to_the_pixels_extract_laposte_pdf_cuts() {
    let mut cases = 0;
    for case in records() {
        if case["call"] != "extractLaPostePdf" {
            continue;
        }
        let name = case["name"].as_str().unwrap();
        let code = case["code"].as_str().unwrap();
        let dpi = number(&case["dpi"]) as u16;
        let bytes = read(VECTOR_A4);
        let today = mb_studio_wasm::extract_laposte_pdf(code, bytes.clone(), dpi).unwrap();
        let stamps =
            import_laposte(bytes, &json!({ "format": code, "dpi": dpi }).to_string()).unwrap();
        let recorded = case["rasters"].as_array().unwrap();
        assert_eq!(stamps.len(), recorded.len(), "{name}");
        assert_eq!(stamps.len(), today.len(), "{name}");
        for ((stamp, raster), cut) in stamps.iter().zip(recorded).zip(&today) {
            let (page, slot, width_um, height_um, columns, rows) = fields(raster);
            assert_eq!(
                (u64::from(stamp.source_page), Some(u64::from(stamp.slot))),
                (page, slot),
                "{name}"
            );
            assert_eq!(
                serde_json::to_value(stamp.size).unwrap(),
                json!({ "width": width_um, "height": height_um }),
                "{name}: slot {slot:?}"
            );
            assert_eq!((width_um, height_um), (63_500, 33_900));
            check_resource(&stamp.image);
            let (width, height, pixels) = decoded(&stamp.image.bytes, dpi);
            assert_eq!(
                (u64::from(width), u64::from(height)),
                (columns, rows),
                "{name}: slot {slot:?}"
            );
            assert_eq!(
                (cut.page, cut.slot, cut.width_um, cut.height_um),
                (stamp.source_page, stamp.slot, 63_500, 33_900)
            );
            assert!(
                pixels == cut.raster.pixels,
                "{name}: page {page}, slot {slot:?}: other pixels than extractLaPostePdf's"
            );
        }
        cases += 1;
    }
    assert_eq!(cases, 2, "the L24A and L16A cases");
}

/// The PNG of one page and of one stamp whose native pixels are the
/// records', and so the module's, which writes the same PNG bytes for the
/// same pixels: a change of the png crate or of its settings shows as a
/// change of the resources' SHA-256s, which the editor stores the images
/// under. Rewrite the hashes only for such a change, and say so in the
/// changelog.
#[test]
fn the_png_of_a_page_and_of_a_stamp_keep_their_hashes() {
    let records = records();
    let raster = |case: &str, index: usize| {
        let case = records
            .iter()
            .find(|record| record["name"] == case)
            .unwrap_or_else(|| panic!("no record {case}"));
        case["rasters"][index]["pixelsSha256"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let content = import_pdf(
        read("fixtures/pdf-import/render-goldens.pdf"),
        r#"{"dpi":203,"pages":[1]}"#,
    )
    .unwrap();
    let page = &content.resources[0];
    assert_eq!(
        sha256_hex(&decoded(&page.bytes, 203).2),
        raster("every page of render-goldens.pdf at 203 dpi", 0),
        "the page's native pixels are the records'"
    );
    assert_eq!(
        (page.resource.sha256.as_str(), page.bytes.len()),
        (PAGE_PNG_SHA256, PAGE_PNG_BYTES),
        "the PNG of page 1 of render-goldens.pdf at 203 dpi"
    );
    let stamps = import_laposte(read(VECTOR_A4), r#"{"format":"L24A","pages":[1]}"#).unwrap();
    let stamp = &stamps[0].image;
    assert_eq!((stamps[0].source_page, stamps[0].slot), (1, 1));
    assert_eq!(
        sha256_hex(&decoded(&stamp.bytes, 203).2),
        raster("the L24A stamps of vector-a4.pdf at 203 dpi", 0),
        "the stamp's native pixels are the records'"
    );
    assert_eq!(
        (stamp.resource.sha256.as_str(), stamp.bytes.len()),
        (STAMP_PNG_SHA256, STAMP_PNG_BYTES),
        "the PNG of slot 1 of the L24A stamps of vector-a4.pdf at 203 dpi"
    );
}

const PAGE_PNG_SHA256: &str = "8d3c82cedac64ae3464a31e13a65169afffb7d235066dbf4b323b325bdf7279c";
const PAGE_PNG_BYTES: usize = 631;
const STAMP_PNG_SHA256: &str = "cf1e424544c746b26886a10c2c1068387baca891fb482f71e8b2a1b5ee182faa";
const STAMP_PNG_BYTES: usize = 3802;

/// The options' `pages` pick the stamps of those pages, in their order.
#[test]
fn the_laposte_import_takes_the_pages_it_is_given() {
    let all = import_laposte(read(VECTOR_A4), r#"{"format":"l24a"}"#).unwrap();
    let pages = |stamps: &[mb_studio_render::import::LaPosteStamp]| {
        stamps
            .iter()
            .map(|stamp| (stamp.source_page, stamp.slot))
            .collect::<Vec<_>>()
    };
    let second = import_laposte(read(VECTOR_A4), r#"{"format":"L24A","pages":[2]}"#).unwrap();
    let both = import_laposte(read(VECTOR_A4), r#"{"format":"L24A","pages":[2,1]}"#).unwrap();
    assert_eq!(all.len(), 30, "21 stamps on page 1 and 9 on page 2");
    assert_eq!(
        pages(&second),
        pages(&all)
            .into_iter()
            .filter(|(page, _)| *page == 2)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        pages(&both),
        [pages(&second), pages(&all)[..21].to_vec()].concat()
    );
    // The default dpi is 203.
    assert_eq!(
        all,
        import_laposte(read(VECTOR_A4), r#"{"format":"L24A","dpi":203}"#).unwrap()
    );
}

/// What `import_pdf` gives: each page of `normalize_pdf`, of its size, as one
/// image element over a PNG of its pixels.
#[test]
fn the_pdf_import_gives_the_pages_of_normalize_pdf_as_images() {
    for case in records() {
        if case["call"] != "normalizePdf" {
            continue;
        }
        let name = case["name"].as_str().unwrap();
        let dpi = number(&case["dpi"]) as u16;
        let bytes = read(&format!(
            "fixtures/pdf-import/{}",
            case["pdf"].as_str().unwrap()
        ));
        let options = if case["firstPageOnly"] == true {
            json!({ "dpi": dpi, "pages": [1] })
        } else {
            json!({ "dpi": dpi })
        };
        let today = mb_studio_wasm::normalize_pdf(
            bytes.clone(),
            dpi,
            case["firstPageOnly"].as_bool().unwrap(),
        )
        .unwrap();
        let content = import_pdf(bytes, &options.to_string()).unwrap();
        let recorded = case["rasters"].as_array().unwrap();
        assert_eq!(content.pages.len(), recorded.len(), "{name}");
        assert_eq!(content.pages.len(), today.len(), "{name}");
        for ((page, raster), normalized) in content.pages.iter().zip(recorded).zip(&today) {
            let (number, _, width_um, height_um, columns, rows) = fields(raster);
            assert_eq!(u64::from(page.source_page), number, "{name}");
            let size = json!({ "width": width_um, "height": height_um });
            assert_eq!(serde_json::to_value(page.size).unwrap(), size, "{name}");
            let [element] = page.elements.as_slice() else {
                panic!("{name}: one element a page");
            };
            let element = serde_json::to_value(element).unwrap();
            let resource = element["resource"].as_str().unwrap();
            assert_eq!(
                element,
                json!({
                    "type": "image",
                    "id": format!("pdf-page-{number}"),
                    "resource": resource,
                    "fit": "stretch",
                    "locked": false,
                    "opacity": 1000,
                    "visible": true,
                    "transform": {
                        "x": 0, "y": 0, "width": width_um, "height": height_um, "rotation": 0,
                    },
                }),
                "{name}"
            );
            let image = content
                .resources
                .iter()
                .find(|image| *image.resource.sha256 == resource)
                .unwrap_or_else(|| panic!("{name}: the page's resource"));
            check_resource(image);
            let (width, height, pixels) = decoded(&image.bytes, dpi);
            assert_eq!((u64::from(width), u64::from(height)), (columns, rows));
            assert_eq!(normalized.page, page.source_page);
            assert!(
                pixels == normalized.raster.pixels,
                "{name}: page {number}: other pixels than normalizePdf's"
            );
        }
        assert_valid(&content, name);
    }
}

/// The `images` golden with the imported pages and resources in place of
/// its own, each resource with its data, validates as a flat file.
fn assert_valid(content: &ImportedContent, name: &str) {
    use base64::Engine as _;
    let mut document: Value =
        serde_json::from_slice(&read("tools/convert-v5/fixtures/expected/images.mbs.json"))
            .unwrap();
    document["pages"] = content
        .pages
        .iter()
        .map(|page| {
            json!({
                "id": format!("page-{}", page.source_page),
                "size": page.size,
                "elements": page.elements,
            })
        })
        .collect();
    document["resources"] = content
        .resources
        .iter()
        .map(|image| {
            let mut resource = serde_json::to_value(&image.resource).unwrap();
            resource["dataBase64"] = base64::engine::general_purpose::STANDARD
                .encode(&image.bytes)
                .into();
            resource
        })
        .collect();
    let json = serde_json::to_vec(&document).unwrap();
    if let Err(errors) = model::validate(&json, Container::Flat, &DocumentLimits::default()) {
        panic!("{name}: the imported content is not a valid document: {errors:?}");
    }
}

/// The options' `pages` pick those pages in their order; a page that is 0,
/// listed twice or past the last page names its index in `pages`, and an
/// empty `pages` is refused.
#[test]
fn the_pdf_import_takes_the_pages_it_is_given() {
    let import = |options: &str| import_pdf(read(VECTOR_A4), options);
    let pages = |content: &ImportedContent| {
        content
            .pages
            .iter()
            .map(|page| page.source_page)
            .collect::<Vec<_>>()
    };
    let every = import(r#"{"dpi":36}"#).unwrap();
    assert_eq!(pages(&every), [1, 2]);
    let reversed = import(r#"{"dpi":36,"pages":[2,1]}"#).unwrap();
    assert_eq!(pages(&reversed), [2, 1]);
    assert_eq!(reversed.pages[0], every.pages[1]);
    assert_eq!(
        reversed
            .resources
            .iter()
            .map(|image| image.resource.sha256.to_string())
            .collect::<Vec<_>>(),
        every
            .resources
            .iter()
            .rev()
            .map(|image| image.resource.sha256.to_string())
            .collect::<Vec<_>>()
    );
    for (options, item) in [
        (r#"{"dpi":36,"pages":[0]}"#, 0),
        (r#"{"dpi":36,"pages":[1,1]}"#, 1),
        (r#"{"dpi":36,"pages":[2,3]}"#, 1),
    ] {
        let error = import(options).unwrap_err();
        assert_eq!(wire(&error), refusal("request.invalid_json", "item", item));
    }
    for options in [
        r#"{"dpi":36,"pages":[]}"#,
        r#"{"dpi":0}"#,
        r#"{"dpi":65536}"#,
        r#"{"pages":[1]}"#,
        r#"{"dpi":36,"pages":[-1]}"#,
        r#"{"dpi":36,"first":true}"#,
    ] {
        assert_eq!(
            import(options).unwrap_err().code().as_str(),
            "request.invalid_json",
            "{options}"
        );
    }
}

/// Two pages of the same pixels share one resource.
#[test]
fn pages_of_the_same_pixels_share_a_resource() {
    let pdf = pdf(&[(100.0, 50.0, "0 g 10 10 30 20 re f"); 3]);
    let content = import_pdf(pdf, r#"{"dpi":72}"#).unwrap();
    assert_eq!(content.pages.len(), 3);
    assert_eq!(content.resources.len(), 1);
    let ids: Vec<Value> = content
        .pages
        .iter()
        .map(|page| serde_json::to_value(&page.elements[0]).unwrap())
        .collect();
    for (index, element) in ids.iter().enumerate() {
        assert_eq!(element["id"], format!("pdf-page-{}", index + 1));
        assert_eq!(
            element["resource"],
            content.resources[0].resource.sha256.as_str()
        );
    }
}

fn wire(error: &StudioError) -> Value {
    serde_json::from_str(&error.wire_json()).unwrap()
}

fn refusal(code: &str, detail: &str, index: u64) -> Value {
    let messages = mb_studio_wasm::ErrorCode::ALL;
    let message = messages
        .iter()
        .find(|known| known.as_str() == code)
        .unwrap()
        .message();
    json!({ "version": 1, "code": code, "message": message, "details": { detail: index } })
}

/// A PDF of one page a `(width, height, content)` triple, in points, with
/// the content stream as given.
fn pdf(pages: &[(f64, f64, &str)]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        String::new(),
    ];
    let mut kids = Vec::new();
    for (width, height, content) in pages {
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
        let stream = objects.len();
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents {stream} 0 R >>"
        ));
        kids.push(format!("{} 0 R", objects.len()));
    }
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        kids.len()
    );
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer << /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

/// How long a refusal may take. The limits refuse a PDF before it is
/// rendered past them, which takes well under a second in a release build;
/// an unoptimised build on a shared CI runner has taken more than 5 s for
/// the five A4 pages at 300 dpi, so it gets a looser bound.
const REFUSAL_BOUND: Duration = if cfg!(debug_assertions) {
    Duration::from_secs(30)
} else {
    Duration::from_secs(5)
};

/// Runs `call` and checks that it is refused with `code`, quickly: the
/// limits refuse the PDF before it is rendered past them.
fn refused(call: impl FnOnce() -> Result<(), StudioError>, code: &str, what: &str) -> Value {
    let started = Instant::now();
    let error = call().expect_err(what);
    let elapsed = started.elapsed();
    assert_eq!(error.code().as_str(), code, "{what}: {}", error.text());
    assert!(
        elapsed < REFUSAL_BOUND,
        "{what}: refused after {elapsed:?}, over {REFUSAL_BOUND:?}"
    );
    wire(&error)
}

/// Large and hostile PDFs: every refusal is a typed error, made before the
/// PDF is rendered past the limits.
#[test]
fn large_and_hostile_pdfs_are_refused_with_typed_errors() {
    let pdf_import = |bytes: Vec<u8>, options: &str| {
        let options = options.to_owned();
        move || import_pdf(bytes, &options).map(drop)
    };
    let laposte = |bytes: Vec<u8>, options: &str| {
        let options = options.to_owned();
        move || import_laposte(bytes, &options).map(drop)
    };
    // Bytes over the input limit, then over the PDF limit.
    refused(
        pdf_import(vec![b' '; 16 * 1024 * 1024 + 1], r#"{"dpi":72}"#),
        "request.too_large",
        "17 MiB of input",
    );
    refused(
        laposte(vec![b' '; 8 * 1024 * 1024 + 1], r#"{"format":"L24A"}"#),
        "pdf.too_large",
        "8 MiB of PDF",
    );
    // A page of 200 inches a side at 300 dpi: 60,000 pixels a side.
    refused(
        pdf_import(pdf(&[(14_400.0, 14_400.0, "")]), r#"{"dpi":300}"#),
        "pdf.too_large",
        "a page of 3.6 gigapixels",
    );
    // A page wider than 65,535 pixels, however few pixels it has.
    refused(
        pdf_import(pdf(&[(100_000.0, 1.0, "")]), r#"{"dpi":72}"#),
        "pdf.too_large",
        "a page 100,000 pixels wide",
    );
    // An A4 page at 520 dpi: 26 megapixels, more than an image may have.
    refused(
        pdf_import(pdf(&[(595.28, 841.89, "")]), r#"{"dpi":520}"#),
        "pdf.too_large",
        "a page of 26 megapixels",
    );
    // Five A4 pages at 300 dpi: 43.5 megapixels in all.
    refused(
        pdf_import(pdf(&[(595.28, 841.89, ""); 5]), r#"{"dpi":300}"#),
        "pdf.too_large",
        "five A4 pages at 300 dpi",
    );
    // 101 pages, whichever are asked for.
    refused(
        pdf_import(pdf(&[(10.0, 10.0, ""); 101]), r#"{"dpi":72,"pages":[1]}"#),
        "pdf.too_large",
        "101 pages",
    );
    // A page of 4,000,000 points, 1,411 m, drawn at 1 dpi in 55,556 x 14
    // pixels: larger than a v6 page, after a page of 100 points that is not.
    let error = refused(
        pdf_import(
            pdf(&[(100.0, 100.0, ""), (4_000_000.0, 1_000.0, "")]),
            r#"{"dpi":1}"#,
        ),
        "pdf.too_large",
        "a page of 1,411 m",
    );
    assert_eq!(error["details"], json!({ "page": 1 }));
    // A page of 10 points at 1 dpi: under a pixel.
    refused(
        pdf_import(pdf(&[(10.0, 10.0, "")]), r#"{"dpi":1}"#),
        "pdf.too_large",
        "a page under a pixel",
    );
    // A page of more points than a float holds, an encrypted PDF, and bytes
    // that are not a PDF.
    refused(
        pdf_import(pdf(&[(1e39, 10.0, "")]), r#"{"dpi":72}"#),
        "pdf.too_large",
        "a page of 10^39 points",
    );
    refused(
        pdf_import(
            b"%PDF-1.7\n1 0 obj << /Encrypt 2 0 R >> endobj\n%%EOF".to_vec(),
            r#"{"dpi":72}"#,
        ),
        "pdf.encrypted",
        "an encrypted PDF",
    );
    refused(
        pdf_import(b"not a PDF".to_vec(), r#"{"dpi":72}"#),
        "pdf.invalid",
        "bytes that are not a PDF",
    );
    refused(
        pdf_import(vec![0xff; 4096], r#"{"dpi":72}"#),
        "pdf.invalid",
        "4 KiB of noise",
    );
    // La Poste: an unknown format, before the PDF is read; a page that is
    // not A4, with its index; no stamp on the pages asked for.
    refused(
        laposte(b"not a PDF".to_vec(), r#"{"format":"L99Z"}"#),
        "laposte.unknown_format",
        "an unknown format",
    );
    let error = refused(
        laposte(
            pdf(&[(595.28, 841.89, ""), (100.0, 100.0, "")]),
            r#"{"format":"L24A","dpi":36}"#,
        ),
        "laposte.not_a4",
        "a page that is not A4",
    );
    assert_eq!(error["details"], json!({ "page": 1 }));
    refused(
        laposte(read(VECTOR_A4), r#"{"format":"L24A","dpi":36,"pages":[3]}"#),
        "request.invalid_json",
        "a page past the last",
    );
    refused(
        laposte(
            pdf(&[
                (595.28, 841.89, ""),
                (595.28, 841.89, "0 g 30 30 500 700 re f"),
            ]),
            r#"{"format":"L24A","dpi":36,"pages":[1]}"#,
        ),
        "laposte.no_stamps",
        "no stamp on the page asked for",
    );
}
