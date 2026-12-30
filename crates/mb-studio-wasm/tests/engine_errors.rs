// SPDX-License-Identifier: AGPL-3.0-or-later
//! The error codes of the Studio module (story E2-36):
//! `fixtures/engine-errors.json` holds every code with its fixed English
//! message, and cases that each give an export a request that fails with
//! one of them: the wire error the export rejects with and the text it
//! threw before story E2-36. `hostCodes` holds the codes that no export
//! returns but the hosts of mb-studio add, with their messages; mb-studio's `tests/engine-errors.test.ts` checks its sources
//! against them.
//!
//! A request's arguments are the export's, in its order, as JSON, with seven
//! forms for what JSON cannot write:
//!
//! - `{"$bytes": "<hex>"}` is a `Uint8Array` of those bytes;
//! - `{"$zeros": <n>}` is a `Uint8Array` of `n` zero bytes;
//! - `{"$utf8": <text>}` is a `Uint8Array` of the text's UTF-8 bytes, the
//!   text a string or one of the forms below that give one (a v6 document's
//!   bytes are `{"$utf8": {"$json": <document>}}`, story E3-04);
//! - `{"$pdf": <document>}` is the `Uint8Array` that `renderPdf` returns for
//!   the document;
//! - `{"$string": "<text>", "$times": <n>}` is the text `n` times over;
//! - `{"$repeat": <value>, "$times": <n>}` is an array of `n` such values;
//! - `{"$json": <value>}` is the JSON text of the value, with the forms in
//!   it read first.
//!
//! The forms are those of mb-printer-sdk's `fixtures/printer-errors.json`
//! (story E2-37), with `$utf8`, `$pdf` and `$json` added. Every case is
//! `native`: this test runs it through the Rust function the export wraps,
//! and `wasm-node-equivalence.cjs` through the Node build.
//!
//! A case with `puts` (story E4-14) first puts each of its resources into
//! the module's store, each an array of `putResource`'s arguments, in the
//! same forms: a font's bytes for `measureText`, which reads its fonts from
//! the store alone. The store is the thread's, or the instance's in Node
//! and Chromium, so each such case puts bytes no other case names.
//!
//! A case with a `feature` runs only in a build with that feature of
//! `mb-studio-wasm`. The one such case, `resource.store_full` (story E2-47),
//! needs `small-store`, whose store holds 1 KiB, since no request of JSON
//! arguments can carry the 256 MiB of the shipped store: this test runs it
//! in such a store (`with_small_store`) when built with the feature, as
//! `cargo test --all-features` builds it. Built without it, the case does not
//! run: only its recorded error is checked, as every case's is, against its
//! code's message and the marker. The Node and Chromium runs, which load the
//! shipped build, skip it.
//!
//! The case of `render.qr_too_small` (story E3-02), a refusal of the v6
//! projection, ran the projection alone, under the feature `projection`,
//! until story E3-04 gave it to `renderPage`, which runs it everywhere.
//!
//! `validationCases` (story E2-40) give `validate` a v6 document and its
//! options, and record what it returns: `{"valid": true}` for a document it
//! accepts, which it returns as the model types write it, or the wire errors
//! of the codes of `mb_studio_render::model::ErrorCode` it refuses one with. The
//! documents are the v6 fixtures of story E1-05, in two more forms:
//!
//! - `{"$file": "<path>"}` is a `Uint8Array` of the bytes of the file at
//!   the path, from the repository's root;
//! - `{"$packaged": "<path>"}` is a `Uint8Array` of the UTF-8 JSON of the
//!   file's document without the `dataBase64` of its resources, as the
//!   `document.json` of a package holds it.
//!
//! Every valid fixture is accepted as a flat file and as a package's
//! `document.json`, every fixture of `fixtures/v6/invalid/` refused read
//! either way, each of `fixtures/v6/invalid-semantic/` refused read as the
//! container, and with the codes, of `SEMANTIC` in `mb-studio-render`'s
//! `tests/validate.rs`, and no error holds the marker of the fixtures
//! (`USERDATA-7f3a`) or of the requests.
//!
//! `noticeCodes` (story E4-24) holds the codes of the notices an export
//! returns beside its file, with their messages, apart from the error codes:
//! `NoticeCode::ALL`, none of them an error or host code. No request rejects
//! with a notice, so none has a case; `tests/engine_outputs.rs` records the
//! notices of each export call.
//!
//! Run with `UPDATE_ENGINE_ERRORS=1` to rewrite the codes, the notice codes,
//! the cases' texts and errors, and the validation results after a change
//! that is meant to change them.
//!
//! The cases of `normalizePdf` and `extractLaPostePdf`, and of `importPdf`
//! and `importLaPoste` (story E3-05), are the PDF module's (story E2-38),
//! which throws the same wire errors: the harnesses run those exports in
//! that module (`PDF_EXPORTS`). Built without its feature,
//! `import-pdf`, this test runs the Studio module's cases alone and checks
//! the PDF cases' recorded errors only; `cargo test --all-features` runs
//! them all.
use mb_studio_render::model::StudioDocument;
use mb_studio_wasm::{ErrorCode, NoticeCode, StudioError};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const FILE: &str = "fixtures/engine-errors.json";
/// The feature of the cases that need a store of 1 KiB (story E2-47).
const SMALL_STORE: &str = "small-store";
const UPDATE: &str = "UPDATE_ENGINE_ERRORS";
/// The string the requests put where a request value could reach a
/// message: document names, element ids and data, template fields and
/// transforms, record values, zone ids, sheet layout ids and the La Poste
/// format.
const MARKER: &str = "e2-36-marker";
/// The cases whose arguments cannot carry the marker: an empty batch, and
/// PDF bytes over a limit, which are zeros.
const UNMARKED: [&str; 3] = [
    "a batch PDF of no label",
    "PDF bytes over the encoded input limit",
    "a PDF over the import limit",
];
/// The string every user-chosen value of the v6 fixtures holds
/// (`fixtures/v6/marked/user-data.json` and the fixtures made from it).
const V6_MARKER: &str = "USERDATA-7f3a";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A value with the forms in it read: `$string` as its text, `$repeat` as
/// its array and `$json` as its JSON text, at any depth.
fn read(value: &Value) -> Value {
    match value {
        Value::Array(items) => items.iter().map(read).collect(),
        Value::Object(object) if object.contains_key("$string") => string(value).into(),
        Value::Object(object) if object.contains_key("$repeat") => {
            let item = read(&object["$repeat"]);
            vec![item; object["$times"].as_u64().unwrap() as usize].into()
        }
        Value::Object(object) if object.contains_key("$json") => {
            serde_json::to_string(&read(&object["$json"]))
                .unwrap()
                .into()
        }
        Value::Object(object) => object
            .iter()
            .map(|(key, value)| (key.clone(), read(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        _ => value.clone(),
    }
}

/// An argument as bytes: `$bytes`, `$zeros`, `$utf8`, `$pdf`, `$file` or
/// `$packaged`.
fn bytes(value: &Value) -> Vec<u8> {
    if let Some(path) = value["$file"].as_str() {
        return fs::read(workspace().join(path)).unwrap();
    }
    if let Some(path) = value["$packaged"].as_str() {
        return serde_json::to_vec(&packaged(path)).unwrap();
    }
    if let Some(hex) = value["$bytes"].as_str() {
        return (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect();
    }
    if let Some(text) = value.get("$utf8") {
        return string(text).into_bytes();
    }
    if let Some(document) = value.get("$pdf") {
        let json = serde_json::to_string(&read(document)).unwrap();
        return mb_studio_wasm::render_pdf(&json).expect("the $pdf document renders");
    }
    let zeros = value["$zeros"]
        .as_u64()
        .unwrap_or_else(|| panic!("not bytes: {value}"));
    vec![0; zeros as usize]
}

/// An argument as a string: a JSON string, `$string` or `$json`.
fn string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ if value.get("$json").is_some() => read(value).as_str().unwrap().to_owned(),
        _ => value["$string"]
            .as_str()
            .unwrap_or_else(|| panic!("not a string: {value}"))
            .repeat(value["$times"].as_u64().unwrap() as usize),
    }
}

/// The document of the file at `path`.
fn document(path: &str) -> Value {
    serde_json::from_slice(&fs::read(workspace().join(path)).unwrap()).unwrap()
}

/// The document of the file at `path` without the `dataBase64` of its
/// resources, as a package's `document.json` holds it.
fn packaged(path: &str) -> Value {
    let mut document = document(path);
    if let Some(resources) = document["resources"].as_array_mut() {
        for resource in resources {
            resource.as_object_mut().unwrap().remove("dataBase64");
        }
    }
    document
}

#[cfg(feature = "import-pdf")]
fn number(value: &Value) -> u16 {
    u16::try_from(value.as_u64().unwrap()).unwrap()
}

/// The exports of the PDF module; every other export is the Studio module's.
const PDF_EXPORTS: [&str; 4] = [
    "normalizePdf",
    "extractLaPostePdf",
    "importPdf",
    "importLaPoste",
];

/// The resources of a case's `puts`, put into the thread's store (story
/// E4-14).
fn put(puts: Option<&Value>) {
    for args in puts.and_then(Value::as_array).into_iter().flatten() {
        mb_studio_wasm::put_resource(&string(&args[0]), &string(&args[1]), bytes(&args[2]))
            .unwrap_or_else(|error| panic!("a put of {args}: {}", error.text()));
    }
}

/// The export of a case, run through the Rust function it wraps: its error,
/// or a panic when it succeeds; `None` for an export of the PDF module in a
/// build without it, and for `measureText` in one without `studio`.
fn run(export: &str, args: &[Value]) -> Option<StudioError> {
    let text = |index: usize| string(&args[index]);
    let result = match export {
        "evaluateTemplate" => mb_studio_wasm::evaluate_template_json(&text(0), &text(1)).map(drop),
        "evaluate" => mb_studio_wasm::evaluate_json(&text(0), &text(1)).map(drop),
        "evaluateTemplateContext" => {
            mb_studio_wasm::evaluate_template_context_json(&text(0), &text(1), &text(2), &text(3))
                .map(drop)
        }
        "materializeRecord" => {
            mb_studio_wasm::materialize_record_json(&text(0), &text(1), &text(2)).map(drop)
        }
        "planZoneBatch" => mb_studio_wasm::plan_zone_batch_json(&text(0), &text(1)).map(drop),
        "materializeZoneBatch" => {
            mb_studio_wasm::materialize_zone_batch_json(&text(0), &text(1), &text(2)).map(drop)
        }
        "renderPacked" => mb_studio_wasm::render_packed(&text(0)).map(drop),
        "renderPng" => mb_studio_wasm::render_png(&text(0)).map(drop),
        "measureDocument" => mb_studio_wasm::measure_document_json(&text(0)).map(drop),
        "renderPdf" => mb_studio_wasm::render_pdf(&text(0)).map(drop),
        "renderBatchPdf" => mb_studio_wasm::render_batch_pdf(&text(0)).map(drop),
        "planSheet" => mb_studio_wasm::plan_sheet_json(&text(0), &text(1), &text(2)).map(drop),
        "buildSheetPdf" => {
            mb_studio_wasm::build_sheet_pdf_json(&text(0), &text(1), &text(2)).map(drop)
        }
        #[cfg(feature = "import-pdf")]
        "normalizePdf" => mb_studio_wasm::normalize_pdf(
            bytes(&args[0]),
            number(&args[1]),
            args[2].as_bool().unwrap(),
        )
        .map(drop),
        #[cfg(feature = "import-pdf")]
        "extractLaPostePdf" => {
            mb_studio_wasm::extract_laposte_pdf(&text(0), bytes(&args[1]), number(&args[2]))
                .map(drop)
        }
        // Story E3-05.
        #[cfg(feature = "import-pdf")]
        "importPdf" => mb_studio_wasm::import_pdf(bytes(&args[0]), &text(1)).map(drop),
        #[cfg(feature = "import-pdf")]
        "importLaPoste" => mb_studio_wasm::import_laposte(bytes(&args[0]), &text(1)).map(drop),
        "renderMonoPage" => mb_studio_wasm::render_mono_page(&text(0)).map(drop),
        "validate" => mb_studio_wasm::validate_json(&bytes(&args[0]), &text(1)).map(drop),
        "putResource" => mb_studio_wasm::put_resource(&text(0), &text(1), bytes(&args[2])),
        "retainResources" => mb_studio_wasm::retain_resources(&text(0)),
        "renderPage" => mb_studio_wasm::render_page(&bytes(&args[0]), &text(1), &text(2)).map(drop),
        "measure" => mb_studio_wasm::measure_json(&bytes(&args[0]), &text(1)).map(drop),
        "materialize" => mb_studio_wasm::materialize_json(&bytes(&args[0]), &text(1)).map(drop),
        "planZoneBatchV6" => {
            mb_studio_wasm::plan_zone_batch_v6_json(&bytes(&args[0]), &text(1)).map(drop)
        }
        "materializeZoneBatchV6" => {
            mb_studio_wasm::materialize_zone_batch_v6_json(&bytes(&args[0]), &text(1)).map(drop)
        }
        "fields" => mb_studio_wasm::fields_json(&bytes(&args[0])).map(drop),
        "resolveRecord" => {
            mb_studio_wasm::resolve_record_json(&bytes(&args[0]), &text(1), &text(2)).map(drop)
        }
        "projectForPrint" => {
            mb_studio_wasm::project_for_print_json(&bytes(&args[0]), &text(1), &text(2)).map(drop)
        }
        // Story E3-05.
        "exportDocument" => mb_studio_wasm::export_document(&bytes(&args[0]), &text(1)).map(drop),
        "planSheetV6" => mb_studio_wasm::plan_sheet_v6_json(&text(0)).map(drop),
        "renderMonoPageV6" => {
            mb_studio_wasm::render_mono_page_v6(&bytes(&args[0]), &text(1), &text(2)).map(drop)
        }
        // Story E4-14.
        #[cfg(feature = "studio")]
        "measureText" => mb_studio_wasm::measure_text(&text(0)).map(drop),
        #[cfg(not(feature = "studio"))]
        "measureText" => return None,
        #[cfg(not(feature = "import-pdf"))]
        export if PDF_EXPORTS.contains(&export) => return None,
        _ => panic!("no native function for {export}"),
    };
    Some(result.expect_err("the request succeeded"))
}

/// Whether `error` is a wire error of 8.2: version 1, a code and message of
/// the codes, and details of indices, a pointer, dots, and the limit and
/// sizes of `print.too_large` only.
fn check_wire(name: &str, error: &Value, messages: &BTreeMap<String, String>) {
    let object = error
        .as_object()
        .unwrap_or_else(|| panic!("{name}: {error}"));
    assert!(
        object
            .keys()
            .all(|key| ["version", "code", "message", "details"].contains(&key.as_str())),
        "{name}: {error}"
    );
    assert_eq!(error["version"], 1, "{name}");
    let code = error["code"].as_str().unwrap();
    assert_eq!(
        messages.get(code).map(String::as_str),
        error["message"].as_str(),
        "{name}: the message of {code}"
    );
    if let Some(details) = error.get("details") {
        let details = details.as_object().unwrap();
        assert!(!details.is_empty(), "{name}: empty details");
        for (key, value) in details {
            match key.as_str() {
                "item" | "page" | "action" | "dots" | "bytes" | "limitBytes" => {
                    assert!(value.is_u64(), "{name}: {key}")
                }
                // The print limits (story E3-06) and those of the isolated
                // PDF import (story E3-51).
                "limit" => assert!(
                    ["request", "document", "memory", "time"]
                        .iter()
                        .any(|limit| value == limit),
                    "{name}: {value}"
                ),
                "field" => assert!(
                    value.as_str().is_some_and(|field| field.starts_with('/')
                        && !field.ends_with('/')
                        && field.len() <= 256),
                    "{name}: {value}"
                ),
                _ => panic!("{name}: detail {key}"),
            }
        }
    }
}

/// The file as the update writes it: each object's keys in the order the
/// description gives them, the arguments as they are.
fn written(file: &Value) -> String {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct File<'a> {
        spdx_license: &'a Value,
        description: &'a Value,
        codes: Vec<Code<'a>>,
        host_codes: Vec<Code<'a>>,
        notice_codes: Vec<Code<'a>>,
        cases: Vec<Case<'a>>,
        validation_cases: Vec<ValidationCase<'a>>,
    }
    #[derive(Serialize)]
    struct ValidationCase<'a> {
        name: &'a Value,
        args: &'a Value,
        result: Outcome<'a>,
    }
    #[derive(Serialize)]
    struct Outcome<'a> {
        valid: &'a Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        errors: Option<Vec<Wire<'a>>>,
    }
    #[derive(Serialize)]
    struct Code<'a> {
        code: &'a Value,
        message: &'a Value,
    }
    #[derive(Serialize)]
    struct Case<'a> {
        name: &'a Value,
        export: &'a Value,
        args: &'a Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        puts: Option<&'a Value>,
        native: &'a Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        feature: Option<&'a Value>,
        text: &'a Value,
        error: Wire<'a>,
    }
    #[derive(Serialize)]
    struct Wire<'a> {
        version: &'a Value,
        code: &'a Value,
        message: &'a Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        details: Option<Details<'a>>,
    }
    #[derive(Serialize)]
    struct Details<'a> {
        #[serde(skip_serializing_if = "Option::is_none")]
        item: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        page: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        action: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        field: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dots: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        limit: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bytes: Option<&'a Value>,
        #[serde(rename = "limitBytes", skip_serializing_if = "Option::is_none")]
        limit_bytes: Option<&'a Value>,
    }
    fn wire(error: &Value) -> Wire<'_> {
        Wire {
            version: &error["version"],
            code: &error["code"],
            message: &error["message"],
            details: error.get("details").map(|details| Details {
                item: details.get("item"),
                page: details.get("page"),
                action: details.get("action"),
                field: details.get("field"),
                dots: details.get("dots"),
                limit: details.get("limit"),
                bytes: details.get("bytes"),
                limit_bytes: details.get("limitBytes"),
            }),
        }
    }
    let ordered = File {
        spdx_license: &file["spdxLicense"],
        description: &file["description"],
        codes: file["codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| Code {
                code: &code["code"],
                message: &code["message"],
            })
            .collect(),
        host_codes: file["hostCodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| Code {
                code: &code["code"],
                message: &code["message"],
            })
            .collect(),
        notice_codes: file["noticeCodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| Code {
                code: &code["code"],
                message: &code["message"],
            })
            .collect(),
        cases: file["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| Case {
                name: &case["name"],
                export: &case["export"],
                args: &case["args"],
                puts: case.get("puts"),
                native: &case["native"],
                feature: case.get("feature"),
                text: &case["text"],
                error: wire(&case["error"]),
            })
            .collect(),
        validation_cases: file["validationCases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| ValidationCase {
                name: &case["name"],
                args: &case["args"],
                result: Outcome {
                    valid: &case["result"]["valid"],
                    errors: case["result"]
                        .get("errors")
                        .map(|errors| errors.as_array().unwrap().iter().map(wire).collect()),
                },
            })
            .collect(),
    };
    serde_json::to_string_pretty(&ordered).unwrap() + "\n"
}

/// Every code with its message, every case with a known code and message,
/// every code in a case, a text never standing for two codes, every request
/// but the unmarked ones holding the marker, no message or detail holding
/// it, and each case failing with its recorded error and text. With
/// `UPDATE_ENGINE_ERRORS=1` the test writes the codes and the cases' texts
/// and errors instead.
#[test]
fn engine_errors_match_the_exports() {
    let path = workspace().join(FILE);
    let mut file: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let update = std::env::var_os(UPDATE).is_some();
    let codes: Vec<Value> = ErrorCode::ALL
        .iter()
        .map(|code| json!({ "code": code.as_str(), "message": code.message() }))
        .collect();
    let notice_codes: Vec<Value> = NoticeCode::ALL
        .iter()
        .map(|code| json!({ "code": code.as_str(), "message": code.message() }))
        .collect();
    if update {
        file["codes"] = codes.clone().into();
        file["noticeCodes"] = notice_codes.clone().into();
    }
    assert_eq!(
        file["codes"],
        Value::from(codes),
        "the codes and messages of ErrorCode"
    );
    assert_eq!(
        file["noticeCodes"],
        Value::from(notice_codes),
        "the codes and messages of NoticeCode"
    );
    let messages: BTreeMap<String, String> = ErrorCode::ALL
        .iter()
        .map(|code| (code.as_str().to_owned(), code.message().to_owned()))
        .collect();
    let mut problems = Vec::new();
    for case in file["cases"].as_array_mut().unwrap() {
        let name = case["name"].as_str().unwrap().to_owned();
        assert_eq!(case["native"], true, "{name}: every case runs natively");
        let args = case["args"].as_array().unwrap().clone();
        let export = case["export"].as_str().unwrap().to_owned();
        put(case.get("puts"));
        let outcome = match case.get("feature").map(|feature| feature.as_str().unwrap()) {
            None => run(&export, &args),
            #[cfg(feature = "small-store")]
            Some(SMALL_STORE) => mb_studio_wasm::with_small_store(|| run(&export, &args)),
            #[cfg(not(feature = "small-store"))]
            Some(SMALL_STORE) => None,
            Some(other) => panic!("{name}: no feature {other}"),
        };
        let Some(error) = outcome else {
            continue;
        };
        let wire: Value = serde_json::from_str(&error.wire_json()).unwrap();
        if update {
            case["error"] = wire;
            case["text"] = error.text().into();
            continue;
        }
        if case["error"] != wire {
            problems.push(format!("{name}: rejects with {wire}"));
        }
        if case["text"] != error.text() {
            problems.push(format!("{name}: the text is {:?}", error.text()));
        }
    }
    validation_cases(&mut file, update, &mut problems);
    if update {
        fs::write(&path, written(&file)).unwrap();
    }
    assert!(
        problems.is_empty(),
        "{}\nRun with {UPDATE}=1 to rewrite the cases if the change is intended.",
        problems.join("\n")
    );
    let mut seen = BTreeSet::new();
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut names = BTreeSet::new();
    for case in file["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        assert!(names.insert(name), "{name}: listed twice");
        let error = &case["error"];
        check_wire(name, error, &messages);
        let code = error["code"].as_str().unwrap();
        seen.insert(code.to_owned());
        assert_eq!(
            case["args"].to_string().contains(MARKER),
            !UNMARKED.contains(&name),
            "{name}: the marker in the request"
        );
        assert!(
            !error.to_string().contains(MARKER),
            "{name}: the error holds request data"
        );
        let text = case["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{name}: no text"));
        if let Some(other) = texts.insert(text.to_owned(), code.to_owned()) {
            assert_eq!(
                other, code,
                "{name}: the text {text:?} stands for two codes"
            );
        }
    }
    let missing: Vec<&str> = messages
        .keys()
        .map(String::as_str)
        .filter(|code| !seen.contains(*code))
        .collect();
    assert!(missing.is_empty(), "codes without a case: {missing:?}");
    let exports: BTreeSet<&str> = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["export"].as_str().unwrap())
        .collect();
    let (pdf, studio): (Vec<&str>, Vec<&str>) = exports
        .iter()
        .partition(|export| PDF_EXPORTS.contains(export));
    assert_eq!(
        studio.len(),
        // The 13 of story E2-36 that stayed in the Studio module, `evaluate`
        // (story E2-39), `putResource` (story E2-35), `validate` (story
        // E2-40), `retainResources` (story E2-47), the seven v6 functions
        // of story E3-04, `projectForPrint` (story E3-06), the three of
        // story E3-05 and `measureText` (story E4-14).
        29,
        "every export of the Studio module that can fail has a case: {exports:?}"
    );
    #[cfg(feature = "import-pdf")]
    assert_eq!(
        pdf.len(),
        // `normalizePdf` and `extractLaPostePdf` of story E2-38, and
        // `importPdf` and `importLaPoste` of story E3-05.
        4,
        "every export of the PDF module has a case: {exports:?}"
    );
    #[cfg(not(feature = "import-pdf"))]
    let _ = pdf;
}

/// What `validate` returns for a validation case, as the case records it:
/// `{"valid": true}` once the returned document is checked, or
/// `{"valid": false, "errors": [...]}`. The document returned is the one
/// given as the model types write it, the schema's defaults filled in, and
/// `validate` accepts it as it is and returns it unchanged.
fn validation_result(name: &str, args: &[Value]) -> Value {
    let options = string(&args[1]);
    let result = mb_studio_wasm::validate_json(&bytes(&args[0]), &options)
        .unwrap_or_else(|error| panic!("{name}: validate failed: {}", error.text()));
    let mut result: Value = serde_json::from_str(&result).unwrap();
    if result["valid"] == true {
        let given = if let Some(path) = args[0]["$file"].as_str() {
            document(path)
        } else {
            packaged(args[0]["$packaged"].as_str().unwrap())
        };
        let typed: StudioDocument = serde_json::from_value(given).unwrap();
        assert_eq!(
            result["document"],
            serde_json::to_value(&typed).unwrap(),
            "{name}: the document returned"
        );
        let again = mb_studio_wasm::validate_json(
            &serde_json::to_vec(&result["document"]).unwrap(),
            &options,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&again).unwrap(),
            result,
            "{name}: the document returned, validated again"
        );
        result.as_object_mut().unwrap().remove("document");
    }
    result
}

/// Whether `error` is a wire error of a refusal of `model::validate`: a
/// code of `model::ErrorCode` with one of its fixed messages, and details of
/// a page and a field only.
fn check_validation_wire(name: &str, error: &Value) {
    let code = error["code"].as_str().unwrap_or_default();
    assert!(
        mb_studio_render_codes().contains(&code),
        "{name}: {code} is not a code of model::ErrorCode"
    );
    let message = error["message"].as_str().unwrap_or_default();
    check_wire(
        name,
        error,
        &BTreeMap::from([(code.to_owned(), message.to_owned())]),
    );
    assert!(
        error
            .get("details")
            .and_then(Value::as_object)
            .is_none_or(|details| details.keys().all(|key| key == "page" || key == "field")),
        "{name}: {error}"
    );
}

fn mb_studio_render_codes() -> Vec<&'static str> {
    mb_studio_render::model::ErrorCode::ALL
        .iter()
        .map(|code| code.as_str())
        .collect()
}

/// The validation cases: each returns its recorded result, every fixture of
/// `fixtures/v6/` is in one (the valid and the invalid ones twice, as a flat
/// file and as a package), the valid fixtures are accepted and the others
/// refused, the semantic ones as `SEMANTIC` expects, and no
/// error holds a marker. With `update`, the results are written instead.
fn validation_cases(file: &mut Value, update: bool, problems: &mut Vec<String>) {
    let mut names = BTreeSet::new();
    let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for case in file["validationCases"].as_array_mut().unwrap() {
        let name = case["name"].as_str().unwrap().to_owned();
        assert!(names.insert(name.clone()), "{name}: listed twice");
        let args = case["args"].as_array().unwrap().clone();
        let result = validation_result(&name, &args);
        for form in ["$file", "$packaged"] {
            if let Some(path) = args[0][form].as_str() {
                files
                    .entry(path.to_owned())
                    .or_default()
                    .push(form.to_owned());
            }
        }
        let text = result.to_string();
        assert!(
            !text.contains(MARKER) && !text.contains(V6_MARKER) && !text.contains("7f3a"),
            "{name}: an error holds user data"
        );
        for error in result["errors"].as_array().into_iter().flatten() {
            check_validation_wire(&name, error);
        }
        if update {
            case["result"] = result;
        } else if case["result"] != result {
            problems.push(format!("{name}: validate returns {result}"));
        }
    }
    let mut on_disk = BTreeMap::new();
    for kind in ["valid", "marked", "invalid", "invalid-semantic"] {
        let folder = workspace().join("fixtures/v6").join(kind);
        for entry in fs::read_dir(folder).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            on_disk.insert(format!("fixtures/v6/{kind}/{name}"), kind);
        }
    }
    for (path, kind) in &on_disk {
        let forms = files.remove(path).unwrap_or_default();
        let expected: &[&str] = if matches!(*kind, "valid" | "marked" | "invalid") {
            &["$file", "$packaged"]
        } else {
            &["$file"]
        };
        assert_eq!(forms, expected, "{path}: its validation cases");
    }
    assert!(
        files.is_empty(),
        "cases of files that are not v6 fixtures: {files:?}"
    );
    semantic_agrees(file);
    for case in file["validationCases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let path = case["args"][0]["$file"]
            .as_str()
            .or(case["args"][0]["$packaged"].as_str());
        let valid = path.is_some_and(|path| matches!(on_disk[path], "valid" | "marked"));
        assert_eq!(case["result"]["valid"], valid, "{name}");
        if !valid {
            assert!(
                case["result"]["errors"]
                    .as_array()
                    .is_some_and(|errors| !errors.is_empty()),
                "{name}: refused without an error"
            );
        }
    }
}

/// Each case of `fixtures/v6/invalid-semantic/` reads its fixture as the
/// container that `SEMANTIC` in `mb-studio-render`'s `tests/validate.rs`
/// names, and is refused with the codes it lists, so a run with
/// `UPDATE_ENGINE_ERRORS=1` cannot record another container or code. The
/// table is read from that file's text: a test cannot import another
/// crate's test.
fn semantic_agrees(file: &Value) {
    let rows = semantic_rows();
    let mut seen = BTreeSet::new();
    for case in file["validationCases"].as_array().unwrap() {
        let Some(path) = case["args"][0]["$file"].as_str() else {
            continue;
        };
        let Some(fixture) = path.strip_prefix("fixtures/v6/invalid-semantic/") else {
            continue;
        };
        let name = case["name"].as_str().unwrap();
        let (container, expected) = rows
            .get(fixture)
            .unwrap_or_else(|| panic!("{name}: no row in SEMANTIC"));
        assert_eq!(
            case["args"][1]["$json"]["container"].as_str(),
            Some(container.as_str()),
            "{name}: SEMANTIC reads it as another container"
        );
        let codes: BTreeSet<&str> = case["result"]["errors"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|error| error["code"].as_str().unwrap())
            .collect();
        let expected: BTreeSet<&str> = expected.iter().map(String::as_str).collect();
        assert_eq!(codes, expected, "{name}: SEMANTIC expects other codes");
        seen.insert(fixture.to_owned());
    }
    let listed: BTreeSet<String> = rows.into_keys().collect();
    assert_eq!(seen, listed, "the invalid-semantic cases and SEMANTIC");
}

/// `SEMANTIC` of `crates/mb-studio-render/tests/validate.rs`: for each
/// fixture, the container (`flat` or `package`) and the wire codes.
fn semantic_rows() -> BTreeMap<String, (String, Vec<String>)> {
    let text =
        fs::read_to_string(workspace().join("crates/mb-studio-render/tests/validate.rs")).unwrap();
    let start = text
        .find("const SEMANTIC:")
        .expect("tests/validate.rs has SEMANTIC");
    let table = &text[start..];
    let table = &table[table.find("= &[").unwrap() + 4..table.find("\n];").unwrap()];
    let codes: BTreeMap<String, &str> = mb_studio_render::model::ErrorCode::ALL
        .iter()
        .map(|code| (format!("{code:?}"), code.as_str()))
        .collect();
    let mut rows = BTreeMap::new();
    for row in table.split("\n    (").skip(1) {
        let strings: Vec<&str> = row.split('"').skip(1).step_by(2).collect();
        let container = if row.contains("Container::Flat") {
            "flat"
        } else if row.contains("Container::Package") {
            "package"
        } else {
            panic!("a SEMANTIC row without a container: {row}");
        };
        let list = &row[row.find("&[").unwrap() + 2..];
        let list = &list[..list.find(']').unwrap()];
        let row_codes = list
            .split(',')
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(|code| {
                codes
                    .get(code)
                    .unwrap_or_else(|| panic!("SEMANTIC names {code}, not a code"))
                    .to_string()
            })
            .collect();
        let previous = rows.insert(strings[0].to_owned(), (container.to_owned(), row_codes));
        assert!(previous.is_none(), "{}: twice in SEMANTIC", strings[0]);
    }
    assert!(rows.len() > 40, "SEMANTIC read as {} rows", rows.len());
    rows
}

/// The host codes are wire codes with a message, none of them a code of
/// `ErrorCode`, each once.
#[test]
fn host_codes_are_apart_from_the_exports() {
    let file: Value =
        serde_json::from_str(&fs::read_to_string(workspace().join(FILE)).unwrap()).unwrap();
    let mut seen = BTreeSet::new();
    let host = file["hostCodes"].as_array().unwrap();
    assert!(!host.is_empty());
    for entry in host {
        let code = entry["code"].as_str().unwrap();
        let message = entry["message"].as_str().unwrap();
        assert!(seen.insert(code), "{code} listed twice");
        assert!(
            ErrorCode::ALL.iter().all(|known| known.as_str() != code),
            "{code} is a code of the exports"
        );
        check_wire(
            code,
            &json!({ "version": 1, "code": code, "message": message }),
            &BTreeMap::from([(code.to_owned(), message.to_owned())]),
        );
    }
}

/// The notice codes (story E4-24) are wire codes with a message, none of
/// them an error code or a host code, each once.
#[test]
fn notice_codes_are_apart_from_the_errors_and_the_hosts() {
    let file: Value =
        serde_json::from_str(&fs::read_to_string(workspace().join(FILE)).unwrap()).unwrap();
    let host: BTreeSet<&str> = file["hostCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["code"].as_str().unwrap())
        .collect();
    let mut seen = BTreeSet::new();
    let notices = file["noticeCodes"].as_array().unwrap();
    assert_eq!(notices.len(), NoticeCode::ALL.len());
    for entry in notices {
        let code = entry["code"].as_str().unwrap();
        let message = entry["message"].as_str().unwrap();
        assert!(seen.insert(code), "{code} listed twice");
        assert!(
            ErrorCode::ALL.iter().all(|known| known.as_str() != code) && !host.contains(code),
            "{code} is an error code"
        );
        check_wire(
            code,
            &json!({ "version": 1, "code": code, "message": message }),
            &BTreeMap::from([(code.to_owned(), message.to_owned())]),
        );
    }
}

/// The `StudioNoticeCode` union of the package's type declarations lists
/// `NoticeCode::ALL`, in its order (story E4-24).
#[test]
fn the_typescript_union_lists_every_notice_code() {
    let source =
        fs::read_to_string(workspace().join("crates/mb-studio-wasm/src/wasm/export_types.rs"))
            .unwrap();
    let union = source
        .split("export type StudioNoticeCode =")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .expect("the StudioNoticeCode union");
    let listed: Vec<&str> = union
        .split('|')
        .map(|item| item.trim().trim_matches('"'))
        .filter(|item| !item.is_empty())
        .collect();
    let codes: Vec<&str> = NoticeCode::ALL.iter().map(|code| code.as_str()).collect();
    assert_eq!(listed, codes);
}

/// The `StudioErrorCode` union of the package's type declarations lists
/// `ErrorCode::ALL`, in its order.
#[test]
fn the_typescript_union_lists_every_code() {
    let source =
        fs::read_to_string(workspace().join("crates/mb-studio-wasm/src/wasm/error_types.rs"))
            .unwrap();
    let union = source
        .split("export type StudioErrorCode =")
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .expect("the StudioErrorCode union");
    let listed: Vec<&str> = union
        .split('|')
        .map(|item| item.trim().trim_matches('"'))
        .filter(|item| !item.is_empty())
        .collect();
    let codes: Vec<&str> = ErrorCode::ALL.iter().map(|code| code.as_str()).collect();
    assert_eq!(listed, codes);
}
