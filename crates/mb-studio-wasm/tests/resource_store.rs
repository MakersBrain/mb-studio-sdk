// SPDX-License-Identifier: AGPL-3.0-or-later
//! The module's resource store (story E2-35): every function that reads a
//! document gives a store-backed document, whose resources were put once and
//! whose `dataBase64` is empty, the result or error it gives that document
//! with its data, for every shared fixture with a resource; a resource the
//! store lacks fails with `resource.missing` and its field; and each resource
//! is hashed once (with the `hash-count` feature, as CI tests).
//!
//! Each test thread has its own store, so the tests do not share resources.

use mb_studio_render::store::sha256_hex;
use mb_studio_render::v5::document::Resource;
use mb_studio_wasm::{ErrorCode, ErrorDetails, StudioError};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

/// Every shared fixture document that has a resource: the render goldens and
/// the documents of the E2-02 plan records, by name, each read as version 5,
/// since only a version 5 document reads from the store.
fn documents_with_resources() -> Vec<(String, String)> {
    let mut documents = Vec::new();
    let goldens: Value = serde_json::from_str(&read("fixtures/wasm/render-goldens.json")).unwrap();
    for case in goldens["cases"].as_array().unwrap() {
        documents.push((
            format!("golden/{}", case["name"]),
            case["document"].to_string(),
        ));
    }
    let records: Value = serde_json::from_str(&read("fixtures/thermal-plan/records.json")).unwrap();
    let mut ids: Vec<&str> = records["records"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|record| record["documents"].as_array().unwrap())
        .map(|id| id.as_str().unwrap())
        .filter(|id| !id.starts_with("golden/"))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let (set, name) = id.split_once('/').unwrap();
        let file = match set {
            "v5" => format!("tools/convert-v5/fixtures/v5/{name}.thermal-input.json"),
            "thermal-plan" => format!("fixtures/thermal-plan/{name}.json"),
            "derived" => format!("fixtures/thermal-plan/derived/{name}.json"),
            _ => panic!("unknown plan record document {id}"),
        };
        documents.push((id.to_owned(), read(&file)));
    }
    documents.retain(|(_, text)| {
        serde_json::from_str::<Value>(text).unwrap()["resources"]
            .as_array()
            .is_some_and(|resources| !resources.is_empty())
    });
    for (_, text) in &mut documents {
        let mut document: Value = serde_json::from_str(text).unwrap();
        document["version"] = json!(5);
        *text = document.to_string();
    }
    assert!(documents.len() >= 10, "only {} documents", documents.len());
    documents
}

/// `text` with each resource the store accepts put and its data emptied, and
/// the hashes of those resources. A resource the store refuses, or whose data
/// does not decode, stays as it is, with its data.
fn store_backed(text: &str) -> (String, Vec<String>) {
    let mut document: Value = serde_json::from_str(text).unwrap();
    let mut stored = Vec::new();
    for resource in document["resources"].as_array_mut().unwrap() {
        let data = resource["dataBase64"].as_str().unwrap().to_owned();
        let sha256 = resource["sha256"].as_str().unwrap().to_owned();
        let media_type = resource["mediaType"].as_str().unwrap().to_owned();
        let bytes = Resource {
            id: String::new(),
            media_type: media_type.clone(),
            sha256: sha256.clone(),
            data_base64: data.clone(),
            stored: None,
        }
        .decoded_bytes();
        if let Some(bytes) = bytes.filter(|_| !data.is_empty())
            && mb_studio_wasm::put_resource(&sha256, &media_type, bytes).is_ok()
        {
            resource["dataBase64"] = json!("");
            stored.push(sha256);
        }
    }
    (document.to_string(), stored)
}

/// A JSON result with the data of the `stored` resources emptied, as a
/// store-backed call returns them, wherever a `resources` array holds them.
fn without_stored(value: &mut Value, stored: &[String]) {
    match value {
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| without_stored(item, stored)),
        Value::Object(object) => {
            for (key, item) in object.iter_mut() {
                if key == "resources"
                    && let Value::Array(resources) = item
                {
                    for resource in resources {
                        if resource["sha256"]
                            .as_str()
                            .is_some_and(|sha256| stored.iter().any(|held| held == sha256))
                        {
                            resource["dataBase64"] = json!("");
                        }
                    }
                } else {
                    without_stored(item, stored);
                }
            }
        }
        _ => {}
    }
}

/// A call's result, which must not be a resource the store lacks.
fn text<T>(result: Result<T, StudioError>) -> Result<T, StudioError> {
    if let Err(error) = &result {
        assert_ne!(
            error.code(),
            ErrorCode::ResourceMissing,
            "missing {:?}",
            error.details().field
        );
    }
    result
}

/// An error's code, message, details and text.
fn error_value(error: &StudioError) -> Value {
    json!({
        "code": error.code().as_str(), "message": error.message(),
        "details": error.details(), "text": error.text(),
    })
}

/// The JSON a materialization gives, or its error's code, message, details
/// and text.
fn materialized(result: Result<String, StudioError>) -> Value {
    match result {
        Ok(text) => serde_json::from_str(&text).unwrap(),
        Err(error) => error_value(&error),
    }
}

fn sheet(result: Result<Vec<u8>, StudioError>) -> Result<Vec<u8>, Value> {
    result.map_err(|error| error_value(&error))
}

/// A one-slot sheet of the document's own size.
fn sheet_layout(text: &str) -> String {
    let document: Value = serde_json::from_str(text).unwrap();
    let (width, height) = (&document["media"]["width"], &document["media"]["height"]);
    json!({
        "kind": "explicit", "id": "store",
        "paperWidthUm": width.as_i64().unwrap() + 2_000, "paperHeightUm": height.as_i64().unwrap() + 2_000,
        "slots": [{"xUm": 1_000, "yUm": 1_000, "widthUm": width, "heightUm": height}],
    })
    .to_string()
}

#[test]
fn a_store_backed_document_gives_every_output_of_the_document_with_its_data() {
    let mut compared = 0;
    for (name, inline) in documents_with_resources() {
        let (stored_text, stored) = store_backed(&inline);
        assert!(!stored.is_empty(), "{name}: no resource stored");
        assert!(stored_text.len() < inline.len(), "{name}");
        let stored_text = stored_text.as_str();
        let inline = inline.as_str();
        assert_eq!(
            mb_studio_wasm::validate_document_json(stored_text).unwrap(),
            mb_studio_wasm::validate_document_json(inline).unwrap(),
            "{name}: validation"
        );
        assert_eq!(
            text(mb_studio_wasm::render_packed(stored_text)),
            text(mb_studio_wasm::render_packed(inline)),
            "{name}: renderPacked"
        );
        assert_eq!(
            text(mb_studio_wasm::render_png(stored_text)),
            text(mb_studio_wasm::render_png(inline)),
            "{name}: renderPng"
        );
        assert_eq!(
            text(mb_studio_wasm::render_pdf(stored_text)),
            text(mb_studio_wasm::render_pdf(inline)),
            "{name}: renderPdf"
        );
        assert_eq!(
            text(mb_studio_wasm::measure_document_json(stored_text)),
            text(mb_studio_wasm::measure_document_json(inline)),
            "{name}: measureDocument"
        );
        assert_eq!(
            text(mb_studio_wasm::render_mono_page(stored_text)),
            text(mb_studio_wasm::render_mono_page(inline)),
            "{name}: renderMonoPage"
        );
        assert_eq!(
            text(mb_studio_wasm::render_batch_pdf(&format!(
                "[{stored_text},{inline},{stored_text}]"
            ))),
            text(mb_studio_wasm::render_batch_pdf(&format!(
                "[{inline},{inline},{inline}]"
            ))),
            "{name}: renderBatchPdf"
        );
        let layout = sheet_layout(inline);
        let options = r#"{"firstSlot":0,"dpi":100}"#;
        assert_eq!(
            sheet(mb_studio_wasm::build_sheet_pdf_json(
                &format!("[{stored_text}]"),
                &layout,
                options
            )),
            sheet(mb_studio_wasm::build_sheet_pdf_json(
                &format!("[{inline}]"),
                &layout,
                options
            )),
            "{name}: buildSheetPdf"
        );
        // A materialized document comes back without the stored data, as it went in.
        let options = r#"{"locale":"fr-FR","currentDate":"2026-12-24"}"#;
        let mut expected = materialized(mb_studio_wasm::materialize_record_json(
            inline, "{}", options,
        ));
        without_stored(&mut expected, &stored);
        assert_eq!(
            materialized(mb_studio_wasm::materialize_record_json(
                stored_text,
                "{}",
                options
            )),
            expected,
            "{name}: materializeRecord"
        );
        compared += 1;
    }
    assert!(compared >= 10);
}

#[test]
fn zone_batches_of_a_store_backed_document_match() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../mb-studio-render/fixtures/materialize/parity.json"
    ))
    .unwrap();
    // The parity fixture has no resource: give it the font golden's.
    let goldens: Value = serde_json::from_str(&read("fixtures/wasm/render-goldens.json")).unwrap();
    let font = goldens["cases"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|case| case["document"]["resources"].as_array().unwrap())
        .find(|resource| resource["mediaType"] == "font/ttf")
        .unwrap()
        .clone();
    let mut document = fixture["document"].clone();
    document["version"] = json!(5);
    document["resources"] = json!([font]);
    let inline = document.to_string();
    let (stored_text, stored) = store_backed(&inline);
    assert_eq!(stored.len(), 1);
    let input = json!({ "recordCount": 3, "zoneIds": fixture["zoneIds"] }).to_string();
    assert_eq!(
        materialized(mb_studio_wasm::plan_zone_batch_json(&stored_text, &input)),
        materialized(mb_studio_wasm::plan_zone_batch_json(&inline, &input))
    );
    let options = json!({
        "zoneIds": fixture["zoneIds"],
        "locale": fixture["options"]["locale"],
        "currentDate": fixture["options"]["currentDate"],
    })
    .to_string();
    let records = fixture["records"].to_string();
    let mut expected = materialized(mb_studio_wasm::materialize_zone_batch_json(
        &inline, &records, &options,
    ));
    assert_eq!(expected.as_array().unwrap().len(), 2);
    without_stored(&mut expected, &stored);
    assert_eq!(
        materialized(mb_studio_wasm::materialize_zone_batch_json(
            &stored_text,
            &records,
            &options
        )),
        expected
    );
}

const ABSENT: &str = "1111111111111111111111111111111111111111111111111111111111111111";

/// The equivalence fixture, as version 5, with one resource that names
/// `sha256` and has no data.
fn naming(sha256: &str) -> String {
    naming_in(5, sha256)
}

fn naming_in(version: u8, sha256: &str) -> String {
    let fixture: Value = serde_json::from_str(&read("fixtures/wasm/equivalence.json")).unwrap();
    let mut document = fixture["document"].clone();
    document["version"] = json!(version);
    document["resources"] =
        json!([{"id": "art", "mediaType": "image/png", "sha256": sha256, "dataBase64": ""}]);
    document.to_string()
}

#[test]
fn a_resource_the_store_lacks_fails_with_its_field() {
    let document = naming(ABSENT);
    let missing = |field: &str| {
        StudioError::new(
            ErrorCode::ResourceMissing,
            format!("resource missing from the store: {field}"),
        )
        .with_details(ErrorDetails {
            field: Some(field.to_owned()),
            ..ErrorDetails::default()
        })
    };
    let single = "/resources/0/dataBase64";
    assert_eq!(
        mb_studio_wasm::validate_document_json(&document),
        Err(missing(single))
    );
    assert_eq!(
        mb_studio_wasm::render_packed(&document),
        Err(missing(single))
    );
    assert_eq!(mb_studio_wasm::render_png(&document), Err(missing(single)));
    assert_eq!(mb_studio_wasm::render_pdf(&document), Err(missing(single)));
    assert_eq!(
        mb_studio_wasm::measure_document_json(&document),
        Err(missing(single))
    );
    assert_eq!(
        mb_studio_wasm::render_mono_page(&document).unwrap_err(),
        missing(single)
    );
    let plain = naming(mb_studio_render::store::EMPTY_SHA256);
    assert_eq!(
        mb_studio_wasm::render_batch_pdf(&format!("[{plain},{document}]")),
        Err(missing("/1/resources/0/dataBase64"))
    );
    assert_eq!(
        mb_studio_wasm::build_sheet_pdf_json(
            &format!("[{document}]"),
            &sheet_layout(&document),
            r#"{"firstSlot":0,"dpi":100}"#,
        ),
        Err(missing("/0/resources/0/dataBase64"))
    );
    for error in [
        mb_studio_wasm::materialize_record_json(&document, "{}", "{}").unwrap_err(),
        mb_studio_wasm::plan_zone_batch_json(&document, r#"{"recordCount":1,"zoneIds":["z"]}"#)
            .unwrap_err(),
        mb_studio_wasm::materialize_zone_batch_json(&document, "[]", r#"{"zoneIds":["z"]}"#)
            .unwrap_err(),
    ] {
        assert_eq!(error, missing(single));
    }
}

#[test]
fn a_resource_without_data_that_names_no_stored_bytes_is_read_as_before() {
    // The hash of zero bytes is a real empty resource, and a malformed hash
    // can be in no store: both are validated as they always were, the first
    // valid, the second not.
    let validated = |sha256: &str| -> Vec<String> {
        serde_json::from_str(&mb_studio_wasm::validate_document_json(&naming(sha256)).unwrap())
            .unwrap()
    };
    assert_eq!(
        validated(mb_studio_render::store::EMPTY_SHA256),
        Vec::<String>::new()
    );
    assert!(mb_studio_wasm::render_png(&naming(mb_studio_render::store::EMPTY_SHA256)).is_ok());
    assert_eq!(
        validated("not-a-hash"),
        ["resource hash mismatch: art", "resource hash mismatch: art"]
    );
    assert_eq!(
        mb_studio_wasm::render_png(&naming("not-a-hash")),
        Err(StudioError::new(
            ErrorCode::DocumentInvalid,
            "resource hash mismatch: art; resource hash mismatch: art"
        ))
    );
    // A version 4 document never reads from the store: its resource without
    // data is an empty resource, whose bytes do not have the hash it names,
    // even where the store holds that hash.
    let bytes = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2\" height=\"1\"/>";
    let held = sha256_hex(bytes);
    mb_studio_wasm::put_resource(&held, "image/svg+xml", bytes.to_vec()).unwrap();
    for sha256 in [ABSENT, held.as_str()] {
        let version_4 = naming_in(4, sha256);
        assert_eq!(
            mb_studio_wasm::validate_document_json(&version_4).unwrap(),
            r#"["resource hash mismatch: art"]"#
        );
        assert_eq!(
            mb_studio_wasm::render_png(&version_4),
            Err(StudioError::new(
                ErrorCode::DocumentInvalid,
                "resource hash mismatch: art"
            ))
        );
    }
}

#[test]
fn put_refuses_a_mismatch_and_too_many_bytes_and_accepts_a_hash_twice() {
    let bytes = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"/>";
    let sha256 = sha256_hex(bytes);
    mb_studio_wasm::put_resource(&sha256, "image/svg+xml", bytes.to_vec()).unwrap();
    mb_studio_wasm::put_resource(&sha256, "image/svg+xml", bytes.to_vec()).unwrap();
    let error =
        mb_studio_wasm::put_resource(&sha256, "image/svg+xml", b"other".to_vec()).unwrap_err();
    assert_eq!(error.code(), ErrorCode::ResourceHashMismatch);
    let error = mb_studio_wasm::put_resource(ABSENT, "image/svg+xml", bytes.to_vec()).unwrap_err();
    assert_eq!(error.code(), ErrorCode::ResourceHashMismatch);
    let error = mb_studio_wasm::put_resource(
        ABSENT,
        "image/png",
        vec![0; mb_studio_render::store::MAX_RESOURCE_BYTES + 1],
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::ResourceTooLarge);
}

#[test]
fn the_limits_reach_the_same_verdict_on_a_store_backed_document() {
    // Bytes that need not decode: the limits refuse them first.
    let resource = |len: usize| {
        let bytes: Vec<u8> = (0..len).map(|index| (index % 251) as u8).collect();
        (sha256_hex(&bytes), base64(&bytes))
    };
    // Over v5's 8 MiB of base64 per resource, and over the 16 MiB input limit.
    for len in [7 * 1024 * 1024, 13 * 1024 * 1024] {
        let (sha256, data) = resource(len);
        let mut document: Value = serde_json::from_str(&naming(&sha256)).unwrap();
        document["resources"][0]["dataBase64"] = json!(data);
        let inline = document.to_string();
        let (stored_text, stored) = store_backed(&inline);
        assert_eq!(stored, [sha256]);
        let expected = text(mb_studio_wasm::render_png(&inline)).unwrap_err();
        assert_eq!(
            text(mb_studio_wasm::render_png(&stored_text)).unwrap_err(),
            expected,
            "{len}"
        );
        assert_eq!(
            mb_studio_wasm::validate_document_json(&stored_text).unwrap(),
            mb_studio_wasm::validate_document_json(&inline).unwrap(),
            "{len}"
        );
        let error = |result: Result<String, StudioError>| error_value(&result.unwrap_err());
        assert_eq!(
            error(mb_studio_wasm::materialize_record_json(
                &stored_text,
                "{}",
                "{}"
            )),
            error(mb_studio_wasm::materialize_record_json(&inline, "{}", "{}")),
            "{len}"
        );
    }
}

#[test]
fn a_store_backed_zone_batch_reaches_the_output_limit_its_data_would() {
    // 4 MiB of bytes, 5.3 MiB of base64: within v5's 8 MiB per resource, but
    // 30 pages of it are over the 128 MiB output limit.
    let bytes: Vec<u8> = (0..4 * 1024 * 1024)
        .map(|index| (index % 251) as u8)
        .collect();
    let fixture: Value = serde_json::from_str(include_str!(
        "../../mb-studio-render/fixtures/materialize/parity.json"
    ))
    .unwrap();
    let mut document = fixture["document"].clone();
    document["version"] = json!(5);
    document["resources"] = json!([{
        "id": "blob", "mediaType": "application/octet-stream",
        "sha256": sha256_hex(&bytes), "dataBase64": base64(&bytes),
    }]);
    let inline = document.to_string();
    let (stored_text, stored) = store_backed(&inline);
    assert_eq!(stored.len(), 1);
    let record = fixture["records"][0].clone();
    let records = Value::Array(vec![record; 60]).to_string();
    let options = json!({"zoneIds": fixture["zoneIds"]}).to_string();
    assert_eq!(fixture["zoneIds"].as_array().unwrap().len(), 2);
    let expected = materialized(mb_studio_wasm::materialize_zone_batch_json(
        &inline, &records, &options,
    ));
    assert_eq!(expected["code"], "materialize.limit_exceeded", "{expected}");
    assert_eq!(
        materialized(mb_studio_wasm::materialize_zone_batch_json(
            &stored_text,
            &records,
            &options
        )),
        expected
    );
}

#[test]
fn a_store_backed_batch_or_sheet_over_the_input_limit_fails_as_its_data_would() {
    // Three documents of 5.3 MiB of base64 each: each within the limits, the
    // request over the 16 MiB input limit.
    let bytes: Vec<u8> = (0..4 * 1024 * 1024)
        .map(|index| (index % 241) as u8)
        .collect();
    let mut document: Value = serde_json::from_str(&naming(&sha256_hex(&bytes))).unwrap();
    document["resources"][0]["dataBase64"] = json!(base64(&bytes));
    let inline = document.to_string();
    let (stored_text, stored) = store_backed(&inline);
    assert_eq!(stored.len(), 1);
    let batch = |text: &str| format!("[{text},{text},{text}]");
    let expected = text(mb_studio_wasm::render_batch_pdf(&batch(&inline))).unwrap_err();
    assert_eq!(expected.text(), "request exceeds encoded input limit");
    assert_eq!(
        text(mb_studio_wasm::render_batch_pdf(&batch(&stored_text))).unwrap_err(),
        expected
    );
    // Too many documents for a batch (100) or a sheet request (1,000): the
    // input limit comes first, as for the documents with their data, whose
    // first check is the input limit.
    let many = |count: usize| format!("[{}]", vec![stored_text.as_str(); count].join(","));
    assert_eq!(
        text(mb_studio_wasm::render_batch_pdf(&many(101))).unwrap_err(),
        expected
    );
    let layout = sheet_layout(&inline);
    let options = r#"{"firstSlot":0,"dpi":100}"#;
    let expected = sheet(mb_studio_wasm::build_sheet_pdf_json(
        &batch(&inline),
        &layout,
        options,
    ))
    .unwrap_err();
    assert_eq!(expected["code"], "request.too_large", "{expected}");
    assert_eq!(
        sheet(mb_studio_wasm::build_sheet_pdf_json(
            &batch(&stored_text),
            &layout,
            options
        ))
        .unwrap_err(),
        expected
    );
    assert_eq!(
        sheet(mb_studio_wasm::build_sheet_pdf_json(
            &many(1_001),
            &layout,
            options
        ))
        .unwrap_err(),
        expected
    );
}

/// The canonical base64 of `bytes`, without a base64 crate.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let value = (u32::from(group[0]) << 16)
            | (u32::from(*group.get(1).unwrap_or(&0)) << 8)
            | u32::from(*group.get(2).unwrap_or(&0));
        for index in 0..4 {
            text.push(if index <= group.len() {
                ALPHABET[(value >> (18 - 6 * index) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    text
}

#[cfg(feature = "hash-count")]
#[test]
fn each_resource_is_hashed_once_however_often_its_documents_are_read() {
    let documents: Vec<(String, String)> = documents_with_resources().into_iter().take(4).collect();
    let before = mb_studio_wasm::resource_hash_count();
    let mut resources = std::collections::BTreeSet::new();
    let stored: Vec<String> = documents
        .iter()
        .map(|(_, text)| {
            let (stored, hashes) = store_backed(text);
            resources.extend(hashes);
            stored
        })
        .collect();
    let put = mb_studio_wasm::resource_hash_count() - before;
    assert_eq!(put, resources.len() as u64);
    for _ in 0..3 {
        for text in &stored {
            let text = text.as_str();
            let _ = store_backed(text);
            let _ = mb_studio_wasm::validate_document_json(text);
            let _ = mb_studio_wasm::render_png(text);
            let _ = mb_studio_wasm::render_mono_page(text);
            let _ = mb_studio_wasm::measure_document_json(text);
            let _ = mb_studio_wasm::render_batch_pdf(&format!("[{text},{text}]"));
            let _ = mb_studio_wasm::materialize_record_json(text, "{}", "{}");
        }
    }
    assert_eq!(mb_studio_wasm::resource_hash_count() - before, put);
    // A document with its data is hashed by each validation, as before.
    let (_, inline) = &documents[0];
    let _ = mb_studio_wasm::validate_document_json(inline);
    assert!(mb_studio_wasm::resource_hash_count() - before > put);
}

#[test]
fn retain_keeps_the_hashes_listed_and_leaves_the_store_as_it_was_on_a_refusal() {
    // Story E2-47.
    let (_, inline) = documents_with_resources().swap_remove(0);
    let expected = mb_studio_wasm::render_packed(&inline).unwrap();
    let (backed, stored) = store_backed(&inline);
    assert!(!stored.is_empty(), "the fixture stores no resource");
    let refused = [
        r#"{"keep": []}"#.to_owned(),
        "[1]".to_owned(),
        "not json".to_owned(),
        json!([stored[0], "A".repeat(64)]).to_string(),
        json!([stored[0], "1".repeat(63)]).to_string(),
        // A valid entry the store lacks before an invalid one: nothing is
        // retained, so nothing the store holds is dropped.
        json!([ABSENT, "A".repeat(64)]).to_string(),
    ];
    for keep in &refused {
        let error = mb_studio_wasm::retain_resources(keep).unwrap_err();
        assert_eq!(error.code(), ErrorCode::RequestInvalidJson, "{keep}");
        assert_eq!(
            mb_studio_wasm::render_packed(&backed).unwrap(),
            expected,
            "{keep} changed the store"
        );
    }
    // A hash the store lacks changes nothing; the kept ones stay.
    let mut keep = stored.clone();
    keep.push(ABSENT.to_owned());
    mb_studio_wasm::retain_resources(&json!(keep).to_string()).unwrap();
    assert_eq!(mb_studio_wasm::render_packed(&backed).unwrap(), expected);
    // Left out, a resource is dropped, and missing until it is put again.
    mb_studio_wasm::retain_resources("[]").unwrap();
    assert_eq!(
        mb_studio_wasm::render_packed(&backed).unwrap_err().code(),
        ErrorCode::ResourceMissing
    );
    let (again, stored_again) = store_backed(&inline);
    assert_eq!((again.as_str(), &stored_again), (backed.as_str(), &stored));
    assert_eq!(mb_studio_wasm::render_packed(&backed).unwrap(), expected);
}

#[cfg(feature = "small-store")]
#[test]
fn a_small_store_refuses_a_put_past_its_ceiling_until_a_retain_frees_room() {
    // Story E2-47: the store of a `small-store` build holds 1 KiB.
    assert_eq!(mb_studio_wasm::SMALL_STORE_BYTES, 1024);
    mb_studio_wasm::with_small_store(|| {
        let [first, second] = [[1u8; 600], [2u8; 600]].map(|bytes| (sha256_hex(&bytes), bytes));
        mb_studio_wasm::put_resource(&first.0, "image/png", first.1.to_vec()).unwrap();
        let full =
            mb_studio_wasm::put_resource(&second.0, "image/png", second.1.to_vec()).unwrap_err();
        assert_eq!(full.code(), ErrorCode::ResourceStoreFull);
        assert_eq!(
            full.message(),
            "The label engine has no room for more images or fonts."
        );
        // A put of the hash held adds nothing, so it still succeeds.
        mb_studio_wasm::put_resource(&first.0, "image/png", first.1.to_vec()).unwrap();
        // Keeping the first frees nothing; dropping it frees room for the
        // second.
        mb_studio_wasm::retain_resources(&json!([first.0]).to_string()).unwrap();
        let still = mb_studio_wasm::put_resource(&second.0, "image/png", second.1.to_vec());
        assert_eq!(still.unwrap_err().code(), ErrorCode::ResourceStoreFull);
        mb_studio_wasm::retain_resources(&json!([second.0]).to_string()).unwrap();
        mb_studio_wasm::put_resource(&second.0, "image/png", second.1.to_vec()).unwrap();
    });
    // The thread's own store, of 256 MiB, is back.
    let large = vec![3u8; 4096];
    mb_studio_wasm::put_resource(&sha256_hex(&large), "image/png", large).unwrap();
}

#[cfg(feature = "small-store")]
#[test]
fn a_small_store_puts_the_threads_store_back_when_its_test_panics() {
    // Story E2-47: a failing test leaves the next one on this thread the
    // store of 256 MiB.
    let unwound = std::panic::catch_unwind(|| {
        mb_studio_wasm::with_small_store(|| panic!("a test that fails"));
    });
    assert!(unwound.is_err());
    let large = vec![4u8; 4096];
    mb_studio_wasm::put_resource(&sha256_hex(&large), "image/png", large).unwrap();
}
