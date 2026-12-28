// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-06: `projectForPrint`, natively, the v5 documents of a print job
//! for the local agent and the cloud, which C2 deletes.
//!
//! - A job with a JPEG of over 20 MB is refused with `print.too_large` under
//!   the services' default limits, before any document is written; within
//!   larger limits each document carries the image's data from the store.
//! - The limits hold to the byte: a document of the limit's length passes,
//!   and one byte more is refused, for each document and for the documents
//!   together.
//! - Each record of the request gives one document for each page the
//!   profile prints, with the record's copies, in the records' order.
//! - The result is each entry as `Document` writes it, the base64 of each
//!   stored resource written in place, whatever its padding.
//! - What the request cannot name is refused with the codes of the other v6
//!   functions.
//!
//! `tools/convert-v5/tests/projection.rs` holds the print form of each
//! converted golden to what the editor sends the agent today. Each test
//! thread has its own store, so the tests do not share resources.
use image::ImageEncoder;
use mb_studio_render::model::StudioDocument;
use mb_studio_render::project::{ProjectOptions, project_page};
use mb_studio_render::store::sha256_hex;
use mb_studio_render::template::{self, Options, Quantity};
use mb_studio_render::v5::Document;
use mb_studio_wasm::{
    DEFAULT_DOCUMENT_BYTES, DEFAULT_REQUEST_BYTES, ErrorCode, PrintLimit, StudioError,
    project_for_print_json,
};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

const TEMPLATE: &str = "tools/convert-v5/fixtures/expected/template.mbs.json";
const MESSAGE: &str = "This design is too large to print through {service}. Use smaller images, or print from this device.";

fn template_golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(TEMPLATE);
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn bytes(document: &Value) -> Vec<u8> {
    serde_json::to_vec(document).unwrap()
}

fn print(document: &[u8], profile: &str, request: &Value) -> Result<Vec<Value>, StudioError> {
    project_for_print_json(document, profile, &request.to_string()).map(|text| {
        let job: Value = serde_json::from_str(&text).unwrap();
        job.as_array().unwrap().clone()
    })
}

/// The length of a document's JSON as the job writes it: compact, which a
/// `Value` writes with the same length whatever the order of its keys.
fn length(document: &Value) -> usize {
    serde_json::to_string(document).unwrap().len()
}

/// A JPEG of over 20 MB and at most 25 megapixels: noise, which does not
/// compress, at quality 100.
fn large_jpeg() -> Vec<u8> {
    let (width, height) = (2_600u32, 2_100u32);
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let pixels: Vec<u8> = (0..width as usize * height as usize * 3)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 100)
        .encode(&pixels, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    assert!(jpeg.len() > 20_000_000, "the JPEG has {} bytes", jpeg.len());
    jpeg
}

/// A page of 40 by 30 mm through a thermal profile at 203 dpi whose one
/// element shows the image resource `sha256`, without its data.
fn image_page(sha256: &str, byte_length: usize) -> Vec<u8> {
    bytes(&json!({
        "createdAt": "2026-12-28T10:00:00Z",
        "fonts": [],
        "format": "makersbrain.studio",
        "id": "large-image",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "outputs": [{
            "colour": {"space": "mono"}, "dpi": 203, "id": "thermal", "kind": "thermal",
            "name": "Thermal 40 x 30 mm",
        }],
        "pages": [{
            "elements": [{
                "fit": "cover", "id": "photo", "resource": sha256, "type": "image",
                "transform": {"height": 26000, "width": 36000, "x": 2000, "y": 2000},
            }],
            "id": "page",
            "size": {"height": 30000, "width": 40000},
        }],
        "resources": [{"byteLength": byte_length, "mediaType": "image/jpeg", "sha256": sha256}],
        "stories": [],
        "title": "A large image",
        "version": 6,
    }))
}

fn limits(request_bytes: usize, document_bytes: usize) -> Value {
    json!({"limits": {"requestBytes": request_bytes, "documentBytes": document_bytes}})
}

/// Story E3-06's criterion: a job with a 20 MB image is refused with
/// `print.too_large` and its message under the default limits, 6 MiB a
/// document and 6 MiB a request, mb-printer-cli's `max_document_bytes`, and
/// its details give the limit, the document's size and the limit; with a
/// document limit of 64 MiB the request limit refuses it. Within limits of
/// 64 MiB the document carries the image's bytes from the store as its
/// base64, and its length is the size the error gave.
#[test]
fn a_job_with_a_20_mb_image_is_refused_with_print_too_large() {
    let jpeg = large_jpeg();
    let sha256 = sha256_hex(&jpeg);
    let document = image_page(&sha256, jpeg.len());
    mb_studio_wasm::put_resource(&sha256, "image/jpeg", jpeg.clone()).unwrap();
    assert_eq!(DEFAULT_REQUEST_BYTES, 6_291_456);
    assert_eq!(DEFAULT_DOCUMENT_BYTES, 6_291_456);

    let error = print(&document, "thermal", &json!({})).unwrap_err();
    assert_eq!(error.code(), ErrorCode::PrintTooLarge);
    assert_eq!(error.code().as_str(), "print.too_large");
    assert_eq!(error.message(), MESSAGE);
    let details = error.details();
    assert_eq!(details.limit, Some(PrintLimit::Document));
    assert_eq!(details.limit_bytes, Some(6_291_456));
    assert_eq!(details.item, Some(0));
    let size = details.bytes.unwrap() as usize;
    assert!(size > jpeg.len().div_ceil(3) * 4, "{size}");
    let wire: Value = serde_json::from_str(&error.wire_json()).unwrap();
    assert_eq!(
        wire,
        json!({
            "version": 1,
            "code": "print.too_large",
            "message": MESSAGE,
            "details": {"item": 0, "limit": "document", "bytes": size, "limitBytes": 6_291_456},
        })
    );

    let mebibytes = 1024 * 1024;
    let error = print(
        &document,
        "thermal",
        &json!({"limits": {"documentBytes": 64 * mebibytes}}),
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::PrintTooLarge);
    assert_eq!(error.details().limit, Some(PrintLimit::Request));
    assert_eq!(error.details().bytes, Some((size + 2) as u32));
    assert_eq!(error.details().limit_bytes, Some(6_291_456));
    assert_eq!(error.details().item, None);

    let job = print(
        &document,
        "thermal",
        &limits(64 * mebibytes, 64 * mebibytes),
    )
    .unwrap();
    let [entry] = job.as_slice() else {
        panic!("{} documents", job.len())
    };
    assert_eq!(length(&entry["document"]), size);
    assert_eq!(entry["page"], "page");
    let printed = Document::from_json(&entry["document"].to_string()).unwrap();
    let [resource] = printed.resources.as_slice() else {
        panic!("{} resources", printed.resources.len())
    };
    assert_eq!(resource.sha256, sha256);
    assert_eq!(resource.data_base64.len(), jpeg.len().div_ceil(3) * 4);
    assert_eq!(resource.decoded_bytes().unwrap(), jpeg);
    printed
        .validate_with_limits(&mb_studio_wasm::v6_limits())
        .unwrap();
}

/// Each limit takes a job of its length to the byte and refuses one byte
/// less: a document's JSON for `documentBytes`, and for `requestBytes` the
/// documents as one JSON array, `[` and `]` with a comma between two.
#[test]
fn the_limits_hold_to_the_byte() {
    let document = bytes(&template_golden());
    let records = json!({"indices": [0, 1]});
    let wide = 64 * 1024 * 1024;
    let job = print(
        &document,
        "thermal",
        &json!({"records": records, "limits": {"requestBytes": wide, "documentBytes": wide}}),
    )
    .unwrap();
    let lengths: Vec<usize> = job.iter().map(|entry| length(&entry["document"])).collect();
    assert_eq!(lengths.len(), 2);
    let total = 2 + lengths[0] + 1 + lengths[1];
    let largest = lengths[0].max(lengths[1]);
    let request = |request_bytes: usize, document_bytes: usize| {
        let mut request = limits(request_bytes, document_bytes);
        request["records"] = records.clone();
        print(&document, "thermal", &request)
    };
    assert_eq!(request(total, largest).unwrap(), job);
    let error = request(total, largest - 1).unwrap_err();
    assert_eq!(error.details().limit, Some(PrintLimit::Document));
    assert_eq!(error.details().bytes, Some(largest as u32));
    let first = usize::from(lengths[0] < largest);
    assert_eq!(error.details().item, Some(first as u32));
    let error = request(total - 1, largest).unwrap_err();
    assert_eq!(error.code(), ErrorCode::PrintTooLarge);
    assert_eq!(error.details().limit, Some(PrintLimit::Request));
    assert_eq!(error.details().bytes, Some(total as u32));
    assert_eq!(error.details().limit_bytes, Some((total - 1) as u32));
    // The first document over the request limit stops the job.
    let error = request(2 + lengths[0] - 1, largest).unwrap_err();
    assert_eq!(error.details().bytes, Some((2 + lengths[0]) as u32));
}

/// An entry of the result as `Document` writes it, with the members after it.
#[derive(serde::Serialize)]
struct Written {
    document: Document,
    #[serde(skip_serializing_if = "Option::is_none")]
    copies: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<u64>,
    page: String,
}

/// PNGs of noise, of 1 by 1 pixel and up, until their lengths leave each
/// remainder by 3, so that their base64 ends with each padding.
fn pngs_of_each_padding() -> Vec<Vec<u8>> {
    let mut pngs: Vec<Vec<u8>> = Vec::new();
    let mut state = 0x2545_f491u32;
    for side in 1u32.. {
        let pixels: Vec<u8> = (0..side * side * 3)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&pixels, side, side, image::ExtendedColorType::Rgb8)
            .unwrap();
        if pngs.iter().all(|other| other.len() % 3 != png.len() % 3) {
            pngs.push(png);
        }
        if pngs.len() == 3 {
            return pngs;
        }
    }
    unreachable!()
}

/// The result is each entry as `Document` writes it once its stored
/// resources are written in: read back and written again, it is the same
/// text, for a job of two records with copies and for a page of three
/// stored images whose base64 ends with each padding.
#[test]
fn the_result_is_each_entry_as_document_writes_it() {
    let rewritten = |text: &str| {
        let job: Vec<Value> = serde_json::from_str(text).unwrap();
        let written: Vec<Written> = job
            .into_iter()
            .map(|entry| Written {
                document: Document::from_json(&entry["document"].to_string()).unwrap(),
                copies: entry.get("copies").cloned(),
                record: entry.get("record").and_then(Value::as_u64),
                page: entry["page"].as_str().unwrap().to_owned(),
            })
            .collect();
        serde_json::to_string(&written).unwrap()
    };
    let template = bytes(&template_golden());
    let request = json!({"records": {"indices": [1, 0]}}).to_string();
    let text = project_for_print_json(&template, "thermal", &request).unwrap();
    assert_eq!(rewritten(&text), text);
    assert!(text.contains(r#""copies":2,"record":1,"page":"page-1"}]"#));

    let pngs = pngs_of_each_padding();
    let mut document: Value =
        serde_json::from_slice(&image_page(&sha256_hex(&pngs[0]), pngs[0].len())).unwrap();
    let mut elements = Vec::new();
    let mut resources = Vec::new();
    for (index, png) in pngs.iter().enumerate() {
        let sha256 = sha256_hex(png);
        mb_studio_wasm::put_resource(&sha256, "image/png", png.clone()).unwrap();
        elements.push(json!({
            "fit": "cover", "id": format!("image-{index}"), "resource": sha256, "type": "image",
            "transform": {"height": 8000, "width": 8000, "x": 2000 + 12000 * index, "y": 2000},
        }));
        resources
            .push(json!({"byteLength": png.len(), "mediaType": "image/png", "sha256": sha256}));
    }
    document["pages"][0]["elements"] = Value::Array(elements);
    document["resources"] = Value::Array(resources);
    let text = project_for_print_json(&bytes(&document), "thermal", "{}").unwrap();
    assert_eq!(rewritten(&text), text);
    let job: Vec<Value> = serde_json::from_str(&text).unwrap();
    let printed = Document::from_json(&job[0]["document"].to_string()).unwrap();
    let mut decoded: Vec<Vec<u8>> = printed
        .resources
        .iter()
        .map(|resource| resource.decoded_bytes().unwrap())
        .collect();
    decoded.sort();
    let mut expected = pngs.clone();
    expected.sort();
    assert_eq!(decoded, expected);
    for padding in ["=", "=="] {
        assert!(
            printed
                .resources
                .iter()
                .any(|resource| resource.data_base64.ends_with(padding))
        );
    }
}

/// The template golden projected for the agent, filled with `record`.
fn agent_form(document: &Value, record: Option<usize>, page: &str) -> Value {
    let mut model: StudioDocument = serde_json::from_value(document.clone()).unwrap();
    if let Some(record) = record {
        let row = model.data.as_ref().unwrap().records[record]
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().to_owned()))
            .collect();
        let options = Options {
            locale: "en",
            current_date: "1970-01-01",
        };
        model = template::materialize(&model, &row, options)
            .unwrap()
            .document;
    }
    let projected = project_page(&model, page, "thermal", &ProjectOptions::default()).unwrap();
    serde_json::to_value(&projected).unwrap()
}

/// Each record gives one document for each page of the profile, the
/// projection with `thermal` off of the document `materialize` fills with
/// it, with the record's index in the request and its copies from the
/// document's `quantityField`, in the records' order, then the pages'.
/// Without records, each page prints as written, without copies.
#[test]
fn each_record_prints_each_page_with_its_copies() {
    let mut document = template_golden();
    let mut second = document["pages"][0].clone();
    second["id"] = json!("page-2");
    document["pages"].as_array_mut().unwrap().push(second);
    let request = json!({"records": {"indices": [1, 0]}});
    let job = print(&bytes(&document), "thermal", &request).unwrap();
    let summary: Vec<(u64, u64, &str)> = job
        .iter()
        .map(|entry| {
            (
                entry["record"].as_u64().unwrap(),
                entry["copies"].as_u64().unwrap(),
                entry["page"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (0, 1, "page-1"),
            (0, 1, "page-2"),
            (1, 2, "page-1"),
            (1, 2, "page-2"),
        ]
    );
    for (entry, (record, page)) in
        job.iter()
            .zip([(1, "page-1"), (1, "page-2"), (0, "page-1"), (0, "page-2")])
    {
        assert_eq!(entry["document"], agent_form(&document, Some(record), page));
    }

    // The profile's pages.
    document["outputs"][0]["pages"] = json!(["page-2"]);
    let job = print(&bytes(&document), "thermal", &request).unwrap();
    let pages: Vec<&Value> = job.iter().map(|entry| &entry["page"]).collect();
    assert_eq!(pages, ["page-2", "page-2"]);

    // Without records, as written.
    let job = print(&bytes(&document), "thermal", &json!({})).unwrap();
    let [entry] = job.as_slice() else {
        panic!("{} documents", job.len())
    };
    assert_eq!(
        entry.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["document", "page"]
    );
    assert_eq!(entry["document"], agent_form(&document, None, "page-2"));
    assert!(entry["document"].to_string().contains("{{"));

    // A copy count the batch refuses is "invalid", as `materialize` gives it.
    let request = json!({"records": {"rows": [{"name": "Gamma", "price": "3", "qty": "many"}]}});
    let job = print(&bytes(&document), "thermal", &request).unwrap();
    assert_eq!(job[0]["copies"], "invalid");
    let model: StudioDocument = serde_json::from_value(document.clone()).unwrap();
    let row = [("name", "Gamma"), ("price", "3"), ("qty", "many")]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    let options = Options {
        locale: "en",
        current_date: "1970-01-01",
    };
    assert_eq!(
        template::materialize(&model, &row, options)
            .unwrap()
            .quantity,
        Some(Quantity::Invalid)
    );
}

/// What a request cannot name is refused as the other v6 functions refuse
/// it: a profile the document lacks or one without a `dpi`, limits outside
/// 1 byte to 128 MiB, another key, more than 1,000 records or documents, a
/// resource the store lacks, and a record that does not fill.
#[test]
fn requests_it_cannot_read_are_refused() {
    let mut document = template_golden();
    document["outputs"].as_array_mut().unwrap().push(json!({
        "id": "pdf", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"},
    }));
    let golden = bytes(&document);
    let code = |profile: &str, request: Value| {
        print(&golden, profile, &request)
            .map(|job| job.len())
            .unwrap_err()
            .code()
    };
    assert_eq!(code("nowhere", json!({})), ErrorCode::RequestInvalidJson);
    assert_eq!(code("pdf", json!({})), ErrorCode::RequestInvalidJson);
    for limit in [0, 128 * 1024 * 1024 + 1] {
        assert_eq!(
            code("thermal", json!({"limits": {"requestBytes": limit}})),
            ErrorCode::RequestInvalidJson
        );
        assert_eq!(
            code("thermal", json!({"limits": {"documentBytes": limit}})),
            ErrorCode::RequestInvalidJson
        );
    }
    assert!(
        print(
            &golden,
            "thermal",
            &json!({"limits": {"requestBytes": 128 * 1024 * 1024}})
        )
        .is_ok()
    );
    assert_eq!(
        code("thermal", json!({"profile": "thermal"})),
        ErrorCode::RequestInvalidJson
    );
    assert_eq!(
        code("thermal", json!({"records": {"indices": [2]}})),
        ErrorCode::RequestInvalidJson
    );
    assert_eq!(
        code("thermal", json!({"records": {"indices": vec![0; 1_001]}})),
        ErrorCode::RequestTooManyDocuments
    );
    let mut two_pages = document.clone();
    let mut second = two_pages["pages"][0].clone();
    second["id"] = json!("page-2");
    two_pages["pages"].as_array_mut().unwrap().push(second);
    let records = json!({"records": {"indices": vec![0; 501]}});
    assert_eq!(
        print(&bytes(&two_pages), "thermal", &records)
            .unwrap_err()
            .code(),
        ErrorCode::RequestTooManyDocuments
    );
    let records = json!({"records": {"indices": vec![0; 500]}});
    assert_eq!(
        print(&bytes(&two_pages), "thermal", &records)
            .unwrap()
            .len(),
        1_000
    );

    let error = print(
        &golden,
        "thermal",
        &json!({"records": {"rows": [{"name": "Alpha", "price": "1"}, {"name": "Beta"}]}}),
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::TemplateUnknownField);
    assert_eq!(error.details().item, Some(1));

    let sha256 = "1111111111111111111111111111111111111111111111111111111111111111";
    let error = print(&image_page(sha256, 3), "thermal", &json!({})).unwrap_err();
    assert_eq!(error.code(), ErrorCode::ResourceMissing);
    assert_eq!(
        error.details().field.as_deref(),
        Some("/resources/0/dataBase64")
    );
}
