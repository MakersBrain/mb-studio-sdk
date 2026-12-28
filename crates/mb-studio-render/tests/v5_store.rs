// SPDX-License-Identifier: AGPL-3.0-or-later
//! A v5 document read from a resource store (story E2-35): an empty
//! `dataBase64` names the stored bytes of its `sha256`, which validation,
//! rendering and serialisation treat as the data the document would carry.
use mb_studio_render::store::{EMPTY_SHA256, ResourceStore, sha256_hex};
use mb_studio_render::v5::{
    Document, ValidationError, document::MissingResource, limits::ProcessingLimits, render,
};

/// A 2 x 1 PNG: one black and one white pixel.
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAAAAADRSSBWAAAAC0lEQVR4nGNg+A8AAQIBAEK+vGgAAAAASUVORK5CYII=";

fn document(data: &str, sha256: &str) -> Document {
    Document::from_json(&format!(
        r#"{{"version":5,"name":"store","media":{{"width":2000,"height":1000,"unit":"micrometre","dpi":254,"orientation":"portrait","printableBounds":{{"x":0,"y":0,"width":2000,"height":1000}},"shape":"rectangle"}},"coordinateSystem":{{"unit":"micrometre","origin":"top-left","rounding":"half-away-from-zero"}},"elements":[{{"type":"image","id":"i","transform":{{"x":0,"y":0,"width":2000,"height":1000}},"zOrder":0,"resource":"art"}}],"resources":[{{"id":"art","mediaType":"image/png","sha256":"{sha256}","dataBase64":"{data}"}}],"fields":[],"extensions":{{}}}}"#
    ))
    .unwrap()
}

fn png() -> (Vec<u8>, String) {
    let inline = document(PNG, EMPTY_SHA256);
    let bytes = inline.resources[0].decoded_bytes().unwrap();
    let sha256 = sha256_hex(&bytes);
    (bytes, sha256)
}

#[test]
fn a_stored_resource_renders_and_serialises_as_its_data_would() {
    let (bytes, sha256) = png();
    let inline = document(PNG, &sha256);
    inline.validate().unwrap();
    let mut store = ResourceStore::new();
    store.put(&sha256, "image/png", bytes.clone()).unwrap();

    let mut stored = document("", &sha256);
    assert!(stored.resources[0].reads_store());
    assert_eq!(stored.resolve_resources(&store), Ok(PNG.len()));
    // Twice reads nothing new.
    assert_eq!(stored.resolve_resources(&store), Ok(PNG.len()));
    assert_eq!(stored.resources[0].encoded_len(), PNG.len());
    assert_eq!(stored.resources[0].decoded_bytes(), Some(bytes.clone()));
    stored.validate().unwrap();
    let options = render::options_for_document(&inline);
    assert_eq!(
        render::render(&stored, options).unwrap().pixels,
        render::render(&inline, options).unwrap().pixels
    );
    // The bytes are never written: the resource keeps its empty data.
    let written: serde_json::Value = serde_json::to_value(&stored).unwrap();
    assert_eq!(written["resources"][0]["dataBase64"], "");
    assert_eq!(written["resources"][0]["sha256"], sha256.as_str());
}

#[test]
fn the_limits_count_the_base64_the_store_stands_in_for() {
    let (bytes, sha256) = png();
    let mut store = ResourceStore::new();
    store.put(&sha256, "image/png", bytes).unwrap();
    let mut stored = document("", &sha256);
    stored.resolve_resources(&store).unwrap();
    let limits = ProcessingLimits {
        max_resource_bytes: PNG.len() - 1,
        ..ProcessingLimits::default()
    };
    let verdict = |document: &Document| document.validate_with_limits(&limits).unwrap_err();
    assert_eq!(verdict(&stored), verdict(&document(PNG, &sha256)));
    assert!(verdict(&stored).contains(&ValidationError::Limit("encoded resource bytes")));
}

#[test]
fn a_resource_the_store_lacks_or_cannot_hold_is_named_or_read_as_before() {
    let (_, sha256) = png();
    let mut stored = document("", &sha256);
    let missing = stored.resolve_resources(&ResourceStore::new()).unwrap_err();
    assert_eq!(missing, MissingResource { index: 0 });
    assert_eq!(missing.field("/2"), "/2/resources/0/dataBase64");
    // Unresolved, it is validated as before: zero bytes do not have its hash.
    assert_eq!(
        stored.validate().unwrap_err(),
        [ValidationError::ResourceHash("art".into())]
    );
    // No data under the hash of zero bytes, or under a malformed hash, is
    // never read from a store.
    for sha256 in [EMPTY_SHA256, "abc"] {
        let mut document = document("", sha256);
        assert!(!document.resources[0].reads_store());
        assert_eq!(document.resolve_resources(&ResourceStore::new()), Ok(0));
        assert!(document.resources[0].stored.is_none());
    }
}

#[test]
fn a_materialized_record_counts_its_stored_base64_towards_the_output_limit() {
    use mb_studio_render::v5::materialize::materialize_record_with_limits;
    let (bytes, sha256) = png();
    let mut store = ResourceStore::new();
    store.put(&sha256, "image/png", bytes).unwrap();
    let inline = document(PNG, &sha256);
    let mut stored = document("", &sha256);
    stored.resolve_resources(&store).unwrap();
    let fields = std::collections::BTreeMap::new();
    let materialize = |document: &Document, max_output_bytes: usize| {
        let limits = ProcessingLimits {
            max_output_bytes,
            ..ProcessingLimits::default()
        };
        materialize_record_with_limits(document, &fields, Default::default(), &limits)
            .map(|_| ())
            .map_err(|error| error.code())
    };
    // The output with its data, to the byte: the store-backed record reaches the same verdict
    // on either side of it, though its own JSON is shorter by the base64.
    let full = serde_json::to_vec(
        &materialize_record_with_limits(
            &inline,
            &fields,
            Default::default(),
            &ProcessingLimits::default(),
        )
        .unwrap(),
    )
    .unwrap()
    .len();
    for limit in [full - 1, full] {
        assert_eq!(
            materialize(&stored, limit),
            materialize(&inline, limit),
            "{limit}"
        );
    }
    assert_eq!(
        materialize(&stored, full - 1),
        Err("materialize.limit_exceeded")
    );
}

/// Embedding a stored resource writes its canonical base64 (story E3-06): the document then
/// serialises as the same document with its data, longer by the base64 the store stood in for,
/// and reads no store.
#[test]
fn an_embedded_resource_serialises_as_its_data_would() {
    let (bytes, sha256) = png();
    let mut store = ResourceStore::new();
    store.put(&sha256, "image/png", bytes).unwrap();
    let inline = document(PNG, &sha256);
    let mut stored = document("", &sha256);
    let encoded = stored.resolve_resources(&store).unwrap();
    let before = serde_json::to_vec(&stored).unwrap().len();
    stored.embed_stored_resources();
    assert!(stored.resources[0].stored.is_none());
    assert!(!stored.resources[0].reads_store());
    assert_eq!(stored.stored_encoded_len(), 0);
    let written = serde_json::to_vec(&stored).unwrap();
    assert_eq!(written, serde_json::to_vec(&inline).unwrap());
    assert_eq!(written.len(), before + encoded);
    stored.validate().unwrap();
    // A resource with its data is left as it is.
    let mut embedded = inline.clone();
    embedded.embed_stored_resources();
    assert_eq!(
        serde_json::to_vec(&embedded).unwrap(),
        serde_json::to_vec(&inline).unwrap()
    );
}
