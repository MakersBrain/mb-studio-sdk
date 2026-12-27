// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-03: `mb_studio_render::template` on v6 documents gives what
//! mb-studio's TypeScript gives on their v4 form, the functions E3 deletes.
//! `fixtures/template/v6-documents.json` (this crate's copy, which CI keeps
//! identical to the repository's) records the TypeScript side: for the
//! corpus `template` golden, the converted known labels (the Sheets
//! templates among them) and the template cases of mb-studio's
//! `derived.test.ts` and `placeholders.test.ts`, what `placeholderFields`,
//! `documentFields`, `documentInputs`, `resolveRecord`, `materializeRecord`
//! and `reviewQuantities` give, and the message of each failure with the
//! code of the engine's error for it. Its description says how the cases
//! were made.
#![cfg(feature = "model")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use mb_studio_render::model::{Container, DocumentLimits, Element, StudioDocument, validate};
use mb_studio_render::template::{self, MaterializeError, Options, Quantity};
use serde_json::{Value, json};

fn crate_file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn read(path: &str) -> Vec<u8> {
    let path = crate_file(path);
    fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn fixture() -> Value {
    serde_json::from_slice(&read("fixtures/template/v6-documents.json")).unwrap()
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("not a string: {value}"))
}

fn array(value: &Value) -> &Vec<Value> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("not an array: {value}"))
}

/// Each document of the fixture by name, read as `validate` reads a flat
/// file, or with serde alone where the fixture says `validate` refuses it.
fn documents(fixture: &Value) -> BTreeMap<String, StudioDocument> {
    let limits = DocumentLimits::default();
    array(&fixture["documents"])
        .iter()
        .map(|entry| {
            let name = text(&entry["name"]).to_owned();
            let v6 = &entry["v6"];
            let bytes = match v6.get("$file") {
                Some(path) => read(text(path)),
                None => serde_json::to_vec(v6).unwrap(),
            };
            let document = if entry.get("validate") == Some(&Value::Bool(false)) {
                assert!(
                    validate(&bytes, Container::Flat, &limits).is_err(),
                    "{name}: validate refuses it"
                );
                serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"))
            } else {
                validate(&bytes, Container::Flat, &limits)
                    .unwrap_or_else(|errors| panic!("{name}: {errors:?}"))
            };
            (name, document)
        })
        .collect()
}

/// A record of the fixture, with `{"$string": text, "$times": n}` read as the
/// text `n` times over.
fn record(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| {
            let value = match value {
                Value::String(value) => value.clone(),
                _ => text(&value["$string"])
                    .repeat(usize::try_from(value["$times"].as_u64().unwrap()).unwrap()),
            };
            (key.clone(), value)
        })
        .collect()
}

/// The texts and data of a document as the fixture lists them: each text
/// frame with its story's text and runs, and each barcode and QR code with
/// its data, in element order.
fn elements(document: &StudioDocument) -> Value {
    let mut listed = Vec::new();
    for element in document.pages.iter().flat_map(|page| &page.elements) {
        match element {
            Element::Text { id, story, .. } => {
                let story = document
                    .stories
                    .iter()
                    .find(|item| item.id == *story)
                    .unwrap();
                let mut entry = json!({ "id": id, "text": story.text });
                if !story.runs.is_empty() {
                    entry["runs"] = serde_json::to_value(&story.runs).unwrap();
                }
                listed.push(entry);
            }
            Element::Barcode { id, data, .. } | Element::QrCode { id, data, .. } => {
                listed.push(json!({ "id": id, "data": data }));
            }
            _ => {}
        }
    }
    Value::Array(listed)
}

fn place(error: &MaterializeError) -> Value {
    match error {
        MaterializeError::Derived { index, .. } => json!({ "derived": index }),
        MaterializeError::Element { page, element, .. } => {
            json!({ "page": page, "element": element })
        }
    }
}

/// The copy is the document but for its stories' texts, runs and paragraph
/// settings, its barcodes' and QR codes' data, and `data`, which it has not.
fn assert_only_templates_change(name: &str, document: &StudioDocument, copy: &StudioDocument) {
    assert!(copy.data.is_none(), "{name}: the copy has no data");
    let mut expected = serde_json::to_value(document).unwrap();
    let actual = serde_json::to_value(copy).unwrap();
    let object = expected.as_object_mut().unwrap();
    object.remove("data");
    for (story, filled) in document.stories.iter().zip(&copy.stories) {
        assert_eq!(story.id, filled.id, "{name}");
        assert_eq!(story.defaults, filled.defaults, "{name}");
        assert_eq!(story.frames, filled.frames, "{name}");
        // Paragraph settings follow their paragraphs (the unit tests of
        // `template` say how): each is one of the story's, or none.
        assert!(
            filled
                .paragraphs
                .iter()
                .all(|settings| story.paragraphs.contains(settings)
                    || serde_json::to_value(settings).unwrap() == json!({})),
            "{name}: paragraph settings come from the story"
        );
    }
    match actual.get("stories") {
        Some(stories) => object.insert("stories".into(), stories.clone()),
        None => object.remove("stories"),
    };
    for (p, page) in array(&actual["pages"]).iter().enumerate() {
        for (e, element) in array(&page["elements"]).iter().enumerate() {
            if let Some(data) = element.get("data") {
                expected["pages"][p]["elements"][e]["data"] = data.clone();
            }
        }
    }
    assert_eq!(expected, actual, "{name}");
}

#[test]
fn placeholder_fields_reads_names_as_the_typescript_does() {
    let fixture = fixture();
    for case in array(&fixture["placeholderFields"]) {
        let sources: Vec<&str> = array(&case["sources"]).iter().map(text).collect();
        assert_eq!(
            json!(template::placeholder_fields(sources.iter().copied())),
            case["fields"],
            "{sources:?}"
        );
    }
}

#[test]
fn fields_are_the_typescript_document_fields_and_inputs() {
    let fixture = fixture();
    let documents = documents(&fixture);
    let listed = array(&fixture["fields"]);
    assert_eq!(
        listed.len(),
        documents.len(),
        "every document has its fields"
    );
    for case in listed {
        let name = text(&case["document"]);
        let fields = template::fields(&documents[name]);
        assert_eq!(json!(fields.placeholders), case["placeholders"], "{name}");
        assert_eq!(json!(fields.inputs), case["inputs"], "{name}");
        let derived: Vec<Value> = fields
            .derived
            .iter()
            .map(|column| json!({ "name": column.name, "expression": column.expression }))
            .collect();
        assert_eq!(Value::Array(derived), case["derived"], "{name}");
    }
}

#[test]
fn materialize_gives_what_the_typescript_gives() {
    let fixture = fixture();
    let documents = documents(&fixture);
    let limits = DocumentLimits::default();
    for case in array(&fixture["materialize"]) {
        let name = text(&case["name"]);
        let document = &documents[text(&case["document"])];
        let record = record(&case["record"]);
        let options = Options {
            locale: text(&case["locale"]),
            current_date: text(&case["currentDate"]),
        };
        let materialized = template::materialize(document, &record, options);
        let resolved = template::resolve_record(document, &record, options);
        if let Some(message) = case.get("error") {
            let error = materialized.expect_err(name);
            assert_eq!(error.template_error().to_string(), text(message), "{name}");
            assert_eq!(error.code(), text(&case["code"]), "{name}");
            assert_eq!(place(&error), case["at"], "{name}");
            match error {
                MaterializeError::Derived { .. } => {
                    assert_eq!(resolved, Err(error), "{name}: resolve_record fails alike");
                }
                MaterializeError::Element { .. } => {
                    assert!(resolved.is_ok(), "{name}: the derived columns resolve");
                }
            }
            continue;
        }
        let materialized = materialized.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(json!(materialized.record), case["resolved"], "{name}");
        assert_eq!(resolved.as_ref(), Ok(&materialized.record), "{name}");
        let quantity = match materialized.quantity {
            None => Value::Null,
            Some(Quantity::Copies(count)) => json!(count),
            Some(Quantity::Invalid) => json!("invalid"),
        };
        assert_eq!(quantity, case["quantity"], "{name}");
        assert_eq!(elements(&materialized.document), case["elements"], "{name}");
        assert_only_templates_change(name, document, &materialized.document);
        // No value holds an expression, so the copy is a valid document.
        validate(
            serde_json::to_vec(&materialized.document).unwrap(),
            Container::Flat,
            &limits,
        )
        .unwrap_or_else(|errors| panic!("{name}: {errors:?}"));
    }
}

/// `resolve_record_lenient` (story E3-04), `resolveRecord`'s lenient mode,
/// which the canvas reads (`currentResolvedRecord`): what `resolve_record`
/// gives for every record it resolves, and for one whose derived column
/// fails, that column's error text after a warning sign, as the TypeScript
/// writes it, with the other columns still computed.
#[test]
fn the_lenient_mode_writes_a_failing_column_s_error_and_goes_on() {
    let fixture = fixture();
    let documents = documents(&fixture);
    let mut failing = 0;
    for case in array(&fixture["materialize"]) {
        let name = text(&case["name"]);
        let document = &documents[text(&case["document"])];
        let record = record(&case["record"]);
        let options = Options {
            locale: text(&case["locale"]),
            current_date: text(&case["currentDate"]),
        };
        let lenient = template::resolve_record_lenient(document, &record, options);
        match template::resolve_record(document, &record, options) {
            Ok(resolved) => assert_eq!(lenient, resolved, "{name}"),
            Err(MaterializeError::Derived { index, source }) => {
                let derived = &document.data.as_ref().unwrap().derived;
                let column = derived[index].name.as_str();
                assert_eq!(lenient[column], format!("\u{26a0} {source}"), "{name}");
                assert_eq!(
                    lenient[column],
                    format!("\u{26a0} {}", text(&case["error"])),
                    "{name}"
                );
                for later in &derived[index + 1..] {
                    assert!(lenient.contains_key(later.name.as_str()), "{name}");
                }
                failing += 1;
            }
            Err(error) => panic!("{name}: {error}"),
        }
    }
    assert!(failing >= 3, "{failing}");
    // derived.test.ts: the broken formula shows its message.
    let broken = template::resolve_record_lenient(
        &documents["derived-broken"],
        &BTreeMap::from([
            ("name".to_owned(), "Jam".to_owned()),
            ("price".to_owned(), "4.5".to_owned()),
        ]),
        Options::default(),
    );
    assert!(
        broken
            .values()
            .any(|value| value.contains("unknown field: missing")),
        "{broken:?}"
    );
}

/// Every valid v6 fixture and converted label: `fields` names every field
/// `materialize` needs, so a record with a value for each of its inputs, or
/// each record the document keeps, fills every expression.
#[test]
fn the_inputs_of_fields_fill_every_valid_fixture() {
    let mut paths: Vec<PathBuf> = ["fixtures/v6/valid", "fixtures/v6/converted"]
        .iter()
        .flat_map(|folder| fs::read_dir(crate_file(folder)).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_str().is_some_and(|path| path.ends_with(".json")))
        .filter(|path| {
            !path.to_str().is_some_and(|path| {
                path.ends_with(".report.json") || path.ends_with(".thermal.json")
            })
        })
        .collect();
    paths.sort();
    assert!(paths.len() >= 9, "{paths:?}");
    let mut filled = 0;
    for path in paths {
        let name = path.display().to_string();
        let document = validate(
            fs::read(&path).unwrap(),
            Container::Flat,
            &DocumentLimits::default(),
        )
        .unwrap_or_else(|errors| panic!("{name}: {errors:?}"));
        let fields = template::fields(&document);
        let kept: Vec<BTreeMap<String, String>> = document
            .data
            .iter()
            .flat_map(|data| &data.records)
            .map(|record| {
                record
                    .iter()
                    .map(|(key, value)| (key.clone(), value.as_str().to_owned()))
                    .collect()
            })
            .collect();
        let records = if kept.is_empty() {
            vec![
                fields
                    .inputs
                    .iter()
                    .map(|input| (input.clone(), format!("<{input}>")))
                    .collect(),
            ]
        } else {
            kept
        };
        for record in &records {
            let materialized = template::materialize(&document, record, Options::default())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let copy = &materialized.document;
            for story in &copy.stories {
                assert!(
                    !story.text.contains("{{"),
                    "{name}: {}",
                    story.text.as_str()
                );
            }
            for element in copy.pages.iter().flat_map(|page| &page.elements) {
                if let Element::Barcode { data, .. } | Element::QrCode { data, .. } = element {
                    assert!(!data.contains("{{"), "{name}: {}", data.as_str());
                }
            }
            assert_only_templates_change(&name, &document, copy);
            filled += 1;
        }
        if let Some(field) = document
            .data
            .as_ref()
            .and_then(|data| data.quantity_field.as_ref())
        {
            for record in &records {
                let copies = template::materialize(&document, record, Options::default())
                    .unwrap()
                    .quantity;
                assert_eq!(copies, Some(template::quantity(record, field)), "{name}");
                assert!(
                    matches!(copies, Some(Quantity::Copies(1..=100))),
                    "{name}: {copies:?}"
                );
            }
        }
    }
    assert!(filled >= 11, "{filled}");
}
