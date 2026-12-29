// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-04: the `Engine` methods on v6 documents, natively.
//!
//! - `renderPage` of each converted golden of the corpus
//!   (`tools/convert-v5/fixtures/expected`, which holds the four of
//!   `fixtures/v6/converted`) gives the raster of its thermal record, the
//!   raster stories E3-01 and E3-02 project it to, from the document with its
//!   data and from its package form with the resources in the store;
//!   `fixtures/engine-v6.json` lists each page with its raster for the Node
//!   and Chromium runs (`pages`), and this test holds the list to the
//!   records.
//! - `materialize` of the `template` golden gives the documents of
//!   `mb_studio_render::template::materialize` (story E3-03) with their copy
//!   counts; `planZoneBatchV6` gives the plans of the v5 `planZoneBatch` for
//!   the same zones and record count; `materializeZoneBatchV6` fills each zone
//!   with E3-03's copy of the record.
//! - `fields` and `resolveRecord` give what mb-studio's TypeScript
//!   `documentInputs` and `resolveRecord` give, by the cases of
//!   `fixtures/template/v6-documents.json`.
//! - A page with a JPEG of over 20 MB renders; the image over 25 megapixels
//!   of `fixtures/engine-errors.json` is refused with `render.resource`.
//!
//! `calls` of `fixtures/engine-v6.json` record the SHA-256 of what each of a
//! few calls returns natively, for the Node and Chromium runs to compare with
//! the module's; for `measure`, without the `layoutVersion` member, which
//! names the build. Three are calls of `projectForPrint` (story E3-06),
//! which `tests/print.rs` tests. Run with `UPDATE_ENGINE_V6=1` to rewrite `pages` and the
//! SHA-256s after a change that is meant to change them.
//!
//! Each test thread has its own store, so the tests do not share resources.
use mb_studio_render::model::{Container, DocumentLimits, Element, StudioDocument, validate};
use mb_studio_render::project::{ProjectOptions, project_page};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use mb_studio_render::template::{self, Options, Quantity};
use mb_studio_render::v5::{document::Resource, limits::ProcessingLimits};
use mb_studio_wasm::{ErrorCode, RgbaPage, StudioError};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const FILE: &str = "fixtures/engine-v6.json";
const UPDATE: &str = "UPDATE_ENGINE_V6";
const CORPUS: &str = "tools/convert-v5/fixtures/expected";
const TEMPLATE: &str = "tools/convert-v5/fixtures/expected/template.mbs.json";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = workspace().join(path);
    fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn json_file(path: &str) -> Value {
    serde_json::from_slice(&read(path)).unwrap()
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

/// The names of the converted goldens, in byte order.
fn corpus() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(workspace().join(CORPUS))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".mbs.json").map(str::to_owned))
        .collect();
    names.sort();
    assert_eq!(names.len(), 18, "the corpus has 18 converted goldens");
    names
}

fn golden_path(name: &str) -> String {
    format!("{CORPUS}/{name}.mbs.json")
}

/// The raster a golden prints by its thermal record: its `v6` raster where
/// it has one (E1 question 4), else the `editor` raster.
fn recorded_raster(name: &str) -> Value {
    let record = json_file(&format!("{CORPUS}/{name}.thermal.json"));
    let raster = record.get("v6").unwrap_or(&record["editor"]);
    json!({
        "width": raster["width"],
        "height": raster["height"],
        "black": raster["black"],
        "sha256": raster["sha256"],
    })
}

/// The page of a golden as `pages` of the fixture lists it: its one page
/// through its one profile, the thermal profile, at the profile's dpi.
fn page_case(name: &str) -> Value {
    let path = golden_path(name);
    let document = json_file(&path);
    assert_eq!(array(&document["pages"]).len(), 1, "{name}");
    assert_eq!(array(&document["outputs"]).len(), 1, "{name}");
    let profile = &document["outputs"][0];
    json!({
        "name": name,
        "document": path,
        "page": document["pages"][0]["id"],
        "options": { "dpi": profile["dpi"], "profile": profile["id"] },
        "raster": recorded_raster(name),
    })
}

/// A page as the thermal records describe a raster: its size, its black
/// dots and the SHA-256 of its dots packed eight to a byte, most significant
/// bit first. Every pixel must be opaque black or white.
fn raster_of(label: &str, page: &RgbaPage) -> Value {
    let (width, height) = (page.width as usize, page.height as usize);
    assert_eq!(page.pixels.len(), width * height * 4, "{label}");
    let stride = width.div_ceil(8);
    let mut packed = vec![0u8; stride * height];
    let mut black = 0;
    for (index, pixel) in page.pixels.as_chunks::<4>().0.iter().enumerate() {
        match pixel {
            [0, 0, 0, 255] => {
                let (x, y) = (index % width, index / width);
                packed[y * stride + x / 8] |= 0x80 >> (x % 8);
                black += 1;
            }
            [255, 255, 255, 255] => {}
            other => panic!("{label}: pixel {index} is {other:?}"),
        }
    }
    json!({
        "width": page.width,
        "height": page.height,
        "black": black,
        "sha256": sha256_hex(&packed),
    })
}

fn render(document: &[u8], page: &str, options: &Value) -> Result<RgbaPage, StudioError> {
    mb_studio_wasm::render_page(document, page, &options.to_string())
}

/// The JSON of `document` without the data of its resources, as a package's
/// `document.json` holds it, after putting each resource with data in the
/// store; and how many it put.
fn package_form(document: &[u8]) -> (Vec<u8>, usize) {
    let mut document: Value = serde_json::from_slice(document).unwrap();
    let mut put = 0;
    let Some(resources) = document.get_mut("resources").and_then(Value::as_array_mut) else {
        return (serde_json::to_vec(&document).unwrap(), 0);
    };
    for resource in resources {
        let Some(data) = resource.as_object_mut().unwrap().remove("dataBase64") else {
            continue;
        };
        let bytes = Resource {
            id: String::new(),
            media_type: String::new(),
            sha256: String::new(),
            data_base64: text(&data).to_owned(),
            stored: None,
        }
        .decoded_bytes()
        .unwrap();
        mb_studio_wasm::put_resource(
            text(&resource["sha256"]),
            text(&resource["mediaType"]),
            bytes,
        )
        .unwrap();
        put += 1;
    }
    (serde_json::to_vec(&document).unwrap(), put)
}

/// A value of the fixture's arguments read: `{"$file": path}` the file's
/// bytes, `{"$document": name}` the JSON of a document of `documents`,
/// `{"$json": value}` the value's JSON text, a string itself.
enum Arg {
    Bytes(Vec<u8>),
    Text(String),
}

fn argument(fixture: &Value, value: &Value) -> Arg {
    if let Some(path) = value.get("$file") {
        Arg::Bytes(read(text(path)))
    } else if let Some(name) = value.get("$document") {
        Arg::Bytes(serde_json::to_vec(&fixture["documents"][text(name)]).unwrap())
    } else if let Some(json) = value.get("$json") {
        Arg::Text(json.to_string())
    } else {
        Arg::Text(text(value).to_owned())
    }
}

/// What a call of the fixture returns natively, as the text the
/// module's export returns; a rendered page as its raster's JSON.
fn call(fixture: &Value, case: &Value) -> String {
    let args: Vec<Arg> = array(&case["args"])
        .iter()
        .map(|value| argument(fixture, value))
        .collect();
    let bytes = |index: usize| match &args[index] {
        Arg::Bytes(bytes) => bytes.as_slice(),
        Arg::Text(_) => panic!("argument {index} is not bytes"),
    };
    let string = |index: usize| match &args[index] {
        Arg::Text(text) => text.as_str(),
        Arg::Bytes(_) => panic!("argument {index} is not text"),
    };
    let name = text(&case["name"]);
    let result = match text(&case["export"]) {
        "materialize" => mb_studio_wasm::materialize_json(bytes(0), string(1)),
        "fields" => mb_studio_wasm::fields_json(bytes(0)),
        "resolveRecord" => mb_studio_wasm::resolve_record_json(bytes(0), string(1), string(2)),
        "measure" => mb_studio_wasm::measure_json(bytes(0), string(1)),
        "planZoneBatchV6" => mb_studio_wasm::plan_zone_batch_v6_json(bytes(0), string(1)),
        "materializeZoneBatchV6" => {
            mb_studio_wasm::materialize_zone_batch_v6_json(bytes(0), string(1))
        }
        "renderPage" => mb_studio_wasm::render_page(bytes(0), string(1), string(2))
            .map(|page| raster_of(name, &page).to_string()),
        "projectForPrint" => mb_studio_wasm::project_for_print_json(bytes(0), string(1), string(2)),
        other => panic!("{name}: no export {other}"),
    };
    result.unwrap_or_else(|error| panic!("{name}: {}", error.text()))
}

/// `text` without its `layoutVersion` member, which names the build.
fn without_layout_version(text: &str) -> String {
    let member = format!(
        ",\"layoutVersion\":{}",
        serde_json::to_string(&mb_studio_wasm::layout_version()).unwrap()
    );
    text.replacen(&member, "", 1)
}

/// The fixture as the update writes it: its members in the order of its
/// description, each object's keys in byte order.
fn written(fixture: &Value) -> String {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct File<'a> {
        spdx_license: &'a Value,
        description: &'a Value,
        pages: &'a Value,
        documents: &'a Value,
        calls: &'a Value,
    }
    let file = File {
        spdx_license: &fixture["spdxLicense"],
        description: &fixture["description"],
        pages: &fixture["pages"],
        documents: &fixture["documents"],
        calls: &fixture["calls"],
    };
    serde_json::to_string_pretty(&file).unwrap() + "\n"
}

/// `pages` lists every golden with its record's raster, and each call
/// returns what its SHA-256 records. With `UPDATE_ENGINE_V6=1`, the test
/// writes them instead.
#[test]
fn the_fixture_matches_the_records_and_the_calls() {
    let path = workspace().join(FILE);
    let mut fixture: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let update = std::env::var_os(UPDATE).is_some();
    let pages: Vec<Value> = corpus().iter().map(|name| page_case(name)).collect();
    if update {
        fixture["pages"] = pages.clone().into();
    }
    assert_eq!(fixture["pages"], Value::from(pages), "pages of {FILE}");
    let calls = fixture["calls"].clone();
    let mut problems = Vec::new();
    for (index, case) in array(&calls).iter().enumerate() {
        let result = without_layout_version(&call(&fixture, case));
        let digest = sha256_hex(result.as_bytes());
        if update {
            fixture["calls"][index]["sha256"] = digest.into();
        } else if case["sha256"] != digest.as_str() {
            problems.push(format!("{}: {result}", text(&case["name"])));
        }
    }
    if update {
        fs::write(&path, written(&fixture)).unwrap();
    }
    assert!(
        problems.is_empty(),
        "{}\nRun with {UPDATE}=1 to rewrite the fixture if the change is intended.",
        problems.join("\n")
    );
}

/// Story E3-04's criterion: `renderPage` of each converted golden, sent as
/// v6, gives the raster of E3-01 and E3-02, its thermal record's; and from
/// its package form, its resources in the store, the same.
#[test]
fn each_converted_golden_renders_its_thermal_record() {
    let mut stored = 0;
    for name in corpus() {
        let case = page_case(&name);
        let document = read(text(&case["document"]));
        let page = text(&case["page"]);
        let flat = render(&document, page, &case["options"])
            .unwrap_or_else(|error| panic!("{name}: {}", error.text()));
        assert_eq!(raster_of(&name, &flat), case["raster"], "{name}");
        assert_eq!(flat.dpi, 203, "{name}");
        let (package, put) = package_form(&document);
        let backed = render(&package, page, &case["options"])
            .unwrap_or_else(|error| panic!("{name}, package: {}", error.text()));
        assert_eq!(backed, flat, "{name}: the package form");
        stored += put;
    }
    assert!(stored >= 5, "only {stored} resources were stored");
}

/// The page keeps its media in micrometres (E2-08), and a profile that is
/// not `mono` is drawn in black and white at the dpi of the options.
#[test]
fn a_page_keeps_its_media_and_a_colour_profile_draws_at_the_options_dpi() {
    let path = golden_path("example-label");
    let document = json_file(&path);
    let page = text(&document["pages"][0]["id"]);
    let thermal = render(
        &read(&path),
        page,
        &json!({"dpi": 600, "profile": "thermal"}),
    )
    .unwrap();
    // The profile's own dpi wins for a mono profile.
    assert_eq!(thermal.dpi, 203);
    assert_eq!(
        thermal.media.width_um,
        document["pages"][0]["size"]["width"]
    );
    assert_eq!(
        thermal.media.height_um,
        document["pages"][0]["size"]["height"]
    );
    assert!(!thermal.media.continuous);
    // The schema keeps a thermal profile mono: the same profile as a PDF's.
    let mut colour = document.clone();
    colour["outputs"][0]["kind"] = json!("pdf");
    colour["outputs"][0]["colour"]["space"] = json!("srgb");
    colour["outputs"][0]["dpi"] = json!(300);
    let colour = serde_json::to_vec(&colour).unwrap();
    let options = json!({"dpi": 406, "profile": "thermal"});
    let drawn = render(&colour, page, &options).unwrap();
    assert_eq!(drawn.dpi, 406);
    assert_eq!(drawn.width, thermal.width * 2);
    raster_of("srgb", &drawn);
}

/// A record fills the page as `materialize` fills the document; without one
/// the page is drawn as written.
#[test]
fn a_record_fills_the_page_before_it_is_drawn() {
    let document = read(TEMPLATE);
    let options = json!({"dpi": 203, "profile": "thermal"});
    let written = render(&document, "page-1", &options).unwrap();
    let record = json!({"dpi": 203, "profile": "thermal", "record": 1});
    let filled = render(&document, "page-1", &record).unwrap();
    let materialized: Value = serde_json::from_str(
        &mb_studio_wasm::materialize_json(&document, r#"{"records": {"indices": [1]}}"#).unwrap(),
    )
    .unwrap();
    let copy = serde_json::to_vec(&materialized[0]["document"]).unwrap();
    assert_eq!(filled, render(&copy, "page-1", &options).unwrap());
    let row = json!({"dpi": 203, "profile": "thermal", "record": {"name": "Beta", "price": "2.50", "qty": "1"}});
    assert_eq!(filled, render(&document, "page-1", &row).unwrap());
    assert_ne!(filled, written);
    assert_eq!(
        raster_of("template", &written),
        recorded_raster("template"),
        "a design prints without a record as written"
    );
    let error = render(
        &document,
        "page-1",
        &json!({"dpi": 203, "profile": "thermal", "record": 2}),
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::RequestInvalidJson);
}

/// A resource that neither the document nor the store holds is
/// `resource.missing` at its data in the v6 document.
#[test]
fn a_resource_the_store_lacks_is_missing_at_its_data() {
    let path = golden_path("product-label");
    let mut document = json_file(&path);
    document["resources"][0]
        .as_object_mut()
        .unwrap()
        .remove("dataBase64");
    let page = text(&document["pages"][0]["id"]).to_owned();
    let error = render(
        &serde_json::to_vec(&document).unwrap(),
        &page,
        &json!({"dpi": 203, "profile": "thermal"}),
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::ResourceMissing);
    assert_eq!(
        error.details().field.as_deref(),
        Some("/resources/0/dataBase64")
    );
}

/// A page of 40 by 30 mm through a thermal profile at 203 dpi whose one
/// element shows the image resource `sha256`.
fn image_page(sha256: &str, media_type: &str, byte_length: usize) -> Vec<u8> {
    serde_json::to_vec(&json!({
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
        "resources": [{"byteLength": byte_length, "mediaType": media_type, "sha256": sha256}],
        "stories": [],
        "title": "A large image",
        "version": 6,
    }))
    .unwrap()
}

/// Story E3-04's criterion: a page with a JPEG of over 20 MB renders, from
/// the store, as a package's page does, where the v5 limits of 8 MiB a
/// resource refuse it; the pixel limit stays (see the next test).
#[test]
fn a_page_with_a_20_mb_jpeg_renders() {
    // Noise does not compress: about three bytes a pixel at quality 100.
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
    drop(pixels);
    assert!(jpeg.len() > 20_000_000, "the JPEG has {} bytes", jpeg.len());
    assert!(u64::from(width) * u64::from(height) <= 25_000_000);
    let sha256 = sha256_hex(&jpeg);
    let length = jpeg.len();

    // The v5 limits refuse it; the limits of the v6 functions take it.
    let document = image_page(&sha256, "image/jpeg", length);
    let model: StudioDocument = serde_json::from_slice(&document).unwrap();
    let mut store = ResourceStore::new();
    store.put(&sha256, "image/jpeg", jpeg.clone()).unwrap();
    let mut projected = project_page(
        &model,
        "page",
        "thermal",
        &ProjectOptions {
            thermal: true,
            ..ProjectOptions::default()
        },
    )
    .unwrap();
    projected.resolve_resources(&store).unwrap();
    assert!(
        projected
            .validate_with_limits(&ProcessingLimits::default())
            .is_err()
    );
    projected
        .validate_with_limits(&mb_studio_wasm::v6_limits())
        .unwrap();

    mb_studio_wasm::put_resource(&sha256, "image/jpeg", jpeg).unwrap();
    let page = render(
        &document,
        "page",
        &json!({"dpi": 203, "profile": "thermal"}),
    )
    .unwrap_or_else(|error| panic!("{}", error.text()));
    let raster = raster_of("jpeg", &page);
    let black = raster["black"].as_u64().unwrap();
    assert!(
        black > 0 && black < u64::from(page.width * page.height),
        "{raster}"
    );
}

/// Story E3-04's criterion: the image over 25 megapixels of
/// `fixtures/engine-errors.json` is refused with `render.resource`, the typed
/// error of an image the v5 limits refuse.
#[test]
fn an_image_over_25_megapixels_is_refused_with_its_typed_error() {
    let errors = json_file("fixtures/engine-errors.json");
    let case = array(&errors["cases"])
        .iter()
        .find(|case| case["name"] == "an image over 25 megapixels to render")
        .unwrap();
    let document = &case["args"][0]["$utf8"]["$json"];
    let resource = &document["resources"][0];
    let bytes = Resource {
        id: String::new(),
        media_type: String::new(),
        sha256: String::new(),
        data_base64: text(&resource["dataBase64"]).to_owned(),
        stored: None,
    }
    .decoded_bytes()
    .unwrap();
    assert_eq!(&bytes[12..16], b"IHDR");
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    assert!(u64::from(width) * u64::from(height) > 25_000_000);
    let error = render(
        &serde_json::to_vec(document).unwrap(),
        text(&case["args"][1]),
        &case["args"][2]["$json"],
    )
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::RenderResource);
}

fn options<'a>(case: &'a Value) -> Options<'a> {
    Options {
        locale: text(&case["locale"]),
        current_date: text(&case["currentDate"]),
    }
}

/// The documents of `fixtures/template/v6-documents.json` by name, as the
/// bytes a call sends.
fn template_documents(fixture: &Value) -> BTreeMap<String, Vec<u8>> {
    array(&fixture["documents"])
        .iter()
        .map(|entry| {
            let v6 = &entry["v6"];
            let bytes = match v6.get("$file") {
                Some(path) => read(text(path)),
                None => serde_json::to_vec(v6).unwrap(),
            };
            (text(&entry["name"]).to_owned(), bytes)
        })
        .collect()
}

/// A record of that fixture, `{"$string": text, "$times": n}` read as the
/// text `n` times over.
fn template_record(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| {
            let value = match value {
                Value::String(value) => value.clone(),
                _ => text(&value["$string"]).repeat(value["$times"].as_u64().unwrap() as usize),
            };
            (key.clone(), value)
        })
        .collect()
}

/// Story E3-04's criterion: `fields` and `resolveRecord` give what the
/// TypeScript `documentInputs` and `resolveRecord` give for the `template`
/// golden, the Sheets templates and the cases of `derived.test.ts` and
/// `placeholders.test.ts`, as `fixtures/template/v6-documents.json` records
/// them; leniently, a failing column holds its error's text.
#[test]
fn fields_and_resolve_record_give_what_the_typescript_gives() {
    let fixture = json_file("fixtures/template/v6-documents.json");
    let documents = template_documents(&fixture);
    for case in array(&fixture["fields"]) {
        let name = text(&case["document"]);
        let fields: Value =
            serde_json::from_str(&mb_studio_wasm::fields_json(&documents[name]).unwrap()).unwrap();
        let expected = json!({
            "placeholders": case["placeholders"],
            "inputs": case["inputs"],
            "derived": case["derived"],
        });
        assert_eq!(fields, expected, "{name}");
    }
    let mut failing = 0;
    for case in array(&fixture["materialize"]) {
        let name = text(&case["name"]);
        let document = &documents[text(&case["document"])];
        let record = template_record(&case["record"]);
        let record_json = serde_json::to_string(&record).unwrap();
        let context = json!({"locale": case["locale"], "currentDate": case["currentDate"]});
        let resolved =
            mb_studio_wasm::resolve_record_json(document, &record_json, &context.to_string());
        let mut lenient_context = context.clone();
        lenient_context["lenient"] = json!(true);
        let lenient: Value = serde_json::from_str(
            &mb_studio_wasm::resolve_record_json(
                document,
                &record_json,
                &lenient_context.to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        match (case.get("resolved"), case["at"].get("derived")) {
            (Some(expected), _) => {
                let resolved: Value = serde_json::from_str(&resolved.unwrap()).unwrap();
                assert_eq!(&resolved, expected, "{name}");
                assert_eq!(&lenient, expected, "{name}: leniently");
            }
            (None, Some(index)) => {
                let error = resolved.unwrap_err();
                assert_eq!(error.code().as_str(), text(&case["code"]), "{name}");
                assert_eq!(
                    error.details().field,
                    Some(format!("/data/derived/{index}/expression")),
                    "{name}"
                );
                let model: StudioDocument = serde_json::from_slice(document).unwrap();
                let column = model.data.as_ref().unwrap().derived[index.as_u64().unwrap() as usize]
                    .name
                    .as_str()
                    .to_owned();
                assert_eq!(
                    lenient[&column],
                    format!("\u{26a0} {}", text(&case["error"])),
                    "{name}"
                );
                failing += 1;
            }
            // An element fails, after the derived columns resolve.
            (None, None) => {
                let model: StudioDocument = serde_json::from_slice(document).unwrap();
                let expected = template::resolve_record(&model, &record, options(case)).unwrap();
                let resolved: Value = serde_json::from_str(&resolved.unwrap()).unwrap();
                assert_eq!(resolved, json!(expected), "{name}");
            }
        }
    }
    assert!(failing >= 3, "{failing}");
}

/// The `copies` of a record as `materialize` writes them.
fn copies(quantity: Option<Quantity>) -> Option<Value> {
    quantity.map(|quantity| match quantity {
        Quantity::Copies(count) => json!(count),
        Quantity::Invalid => json!("invalid"),
    })
}

/// Story E3-04's criterion: `materialize` of the `template` golden with its
/// records gives the documents E3-03 gives, with the copy count of its
/// `quantityField`; and of rows, each row's.
#[test]
fn materialize_gives_the_documents_e3_03_gives() {
    let bytes = read(TEMPLATE);
    let document: StudioDocument = serde_json::from_slice(&bytes).unwrap();
    let records: Vec<BTreeMap<String, String>> = document
        .data
        .as_ref()
        .unwrap()
        .records
        .iter()
        .map(|record| {
            record
                .iter()
                .map(|(key, value)| (key.clone(), value.as_str().to_owned()))
                .collect()
        })
        .collect();
    assert_eq!(records.len(), 2);
    let output: Value = serde_json::from_str(
        &mb_studio_wasm::materialize_json(&bytes, r#"{"records": {"indices": [0, 1]}}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(array(&output).len(), 2);
    for (index, record) in records.iter().enumerate() {
        let expected = template::materialize(&document, record, Options::default()).unwrap();
        assert_eq!(
            output[index]["document"],
            json!(expected.document),
            "record {index}"
        );
        assert_eq!(
            output[index].get("copies").cloned(),
            copies(expected.quantity)
        );
    }
    assert_eq!(output[0]["copies"], 2);
    assert_eq!(output[1]["copies"], 1);

    let fixture = json_file("fixtures/template/v6-documents.json");
    let cases: Vec<&Value> = array(&fixture["materialize"])
        .iter()
        .filter(|case| case["document"] == "template" && case.get("resolved").is_some())
        .collect();
    let rows: Vec<BTreeMap<String, String>> = cases
        .iter()
        .map(|case| template_record(&case["record"]))
        .collect();
    let request = json!({"records": {"rows": rows}, "locale": "en", "currentDate": "1970-01-01"});
    let output: Value = serde_json::from_str(
        &mb_studio_wasm::materialize_json(&bytes, &request.to_string()).unwrap(),
    )
    .unwrap();
    for (index, case) in cases.iter().enumerate() {
        let name = text(&case["name"]);
        let expected = template::materialize(&document, &rows[index], options(case)).unwrap();
        assert_eq!(
            output[index]["document"],
            json!(expected.document),
            "{name}"
        );
        assert_eq!(output[index]["copies"], case["quantity"], "{name}");
    }
    let error = mb_studio_wasm::materialize_json(&bytes, r#"{"records": {"indices": [0, 2]}}"#)
        .unwrap_err();
    assert_eq!(error.code(), ErrorCode::RequestInvalidJson);
    let many = json!({"records": {"indices": vec![0; 1_001]}});
    let error = mb_studio_wasm::materialize_json(&bytes, &many.to_string()).unwrap_err();
    assert_eq!(error.code(), ErrorCode::RequestTooManyDocuments);
}

/// The zoned design of the fixture: the `template` golden on a page of four
/// zones, with a group.
fn zoned() -> (Value, Vec<u8>) {
    let document = json_file(FILE)["documents"]["zoned-template"].clone();
    let bytes = serde_json::to_vec(&document).unwrap();
    validate(&bytes, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("the zoned design: {errors:?}"));
    (document, bytes)
}

/// The zoned design projected for the v5 zone batch, which reads only its
/// zones and validates it.
fn zoned_v5() -> String {
    let (_, bytes) = zoned();
    let document: StudioDocument = serde_json::from_slice(&bytes).unwrap();
    let projected =
        project_page(&document, "page-1", "thermal", &ProjectOptions::default()).unwrap();
    serde_json::to_string(&projected).unwrap()
}

/// Story E3-04's criterion: the zone batch plans of a v6 page equal today's
/// `planZoneBatch` of its v5 projection for the same zones and record count,
/// and so do its errors.
#[test]
fn zone_batch_plans_are_today_s() {
    let (_, bytes) = zoned();
    let v5 = zoned_v5();
    let zones = ["z1", "z2", "z3", "z4"];
    for count in [0u32, 1, 3, 4, 5, 9, 400] {
        for selection in [&zones[..1], &zones[..2], &["z3", "z1"][..], &zones[..]] {
            let request = json!({"recordCount": count, "zones": selection});
            let input = json!({"recordCount": count, "zoneIds": selection});
            let v6 = mb_studio_wasm::plan_zone_batch_v6_json(&bytes, &request.to_string());
            let today = mb_studio_wasm::plan_zone_batch_json(&v5, &input.to_string());
            match (v6, today) {
                (Ok(v6), Ok(today)) => assert_eq!(v6, today, "{request}"),
                (Err(v6), Err(today)) => assert_eq!(v6.wire_json(), today.wire_json(), "{request}"),
                (v6, today) => panic!("{request}: {v6:?} against {today:?}"),
            }
        }
    }
    for selection in [&[][..], &["z1", "z1"][..], &["z1", "nowhere"][..]] {
        let request = json!({"recordCount": 3, "zones": selection});
        let input = json!({"recordCount": 3, "zoneIds": selection});
        let v6 = mb_studio_wasm::plan_zone_batch_v6_json(&bytes, &request.to_string()).unwrap_err();
        let today = mb_studio_wasm::plan_zone_batch_json(&v5, &input.to_string()).unwrap_err();
        assert_eq!(v6.wire_json(), today.wire_json(), "{request}");
    }
    let request = json!({"recordCount": 1_001, "zones": ["z1"]});
    let error = mb_studio_wasm::plan_zone_batch_v6_json(&bytes, &request.to_string()).unwrap_err();
    assert_eq!(error.code(), ErrorCode::RequestTooManyDocuments);
}

/// `id` without the suffix the batch gave it.
fn base_id<'a>(id: &'a str, suffix: &str) -> &'a str {
    id.strip_suffix(suffix)
        .unwrap_or_else(|| panic!("{id} does not end in {suffix}"))
}

/// Story E3-04's criterion: `materializeZoneBatchV6` gives one valid
/// document per batch page, each zone holding E3-03's copy of its record,
/// placed in the zone, under ids that end in `:record:<r>:zone:<zone>`; each
/// renders.
#[test]
fn a_zone_batch_fills_each_zone_with_e3_03_s_copy() {
    let (design, bytes) = zoned();
    let document: StudioDocument = serde_json::from_slice(&bytes).unwrap();
    let rows: Vec<BTreeMap<String, String>> = (0..6)
        .map(|index| {
            BTreeMap::from([
                ("name".to_owned(), format!("Item {index}")),
                ("price".to_owned(), format!("{index}.50")),
                ("qty".to_owned(), "1".to_owned()),
            ])
        })
        .collect();
    let zones = ["z2", "z1", "z4", "z3"];
    let request = json!({"records": {"rows": rows}, "zones": zones});
    let output: Vec<Value> = serde_json::from_str(
        &mb_studio_wasm::materialize_zone_batch_v6_json(&bytes, &request.to_string()).unwrap(),
    )
    .unwrap();
    let plan: Value = serde_json::from_str(
        &mb_studio_wasm::plan_zone_batch_v6_json(
            &bytes,
            &json!({"recordCount": rows.len(), "zones": zones}).to_string(),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(output.len() as u64, plan["pageCount"].as_u64().unwrap());
    assert_eq!(output.len(), 2);
    let page_elements = array(&design["pages"][0]["elements"]).len();
    for (number, page) in output.iter().enumerate() {
        let bytes = serde_json::to_vec(page).unwrap();
        let checked = validate(&bytes, Container::Flat, &DocumentLimits::default())
            .unwrap_or_else(|errors| panic!("batch page {number}: {errors:?}"));
        assert!(checked.data.is_none());
        assert_eq!(checked.pages.len(), 1);
        assert_eq!(
            page["title"],
            format!("Template on a sheet of four page {}", number + 1)
        );
        assert_eq!(page["pages"][0]["zones"], design["pages"][0]["zones"]);
        let raster = render(&bytes, "page-1", &json!({"dpi": 203, "profile": "thermal"}))
            .unwrap_or_else(|error| panic!("batch page {number}: {}", error.text()));
        raster_of("batch page", &raster);
    }
    let placements = array(&plan["placements"]);
    assert_eq!(placements.len(), rows.len());
    for placement in placements {
        let record = placement["record"].as_u64().unwrap() as usize;
        let zone = text(&placement["zone"]);
        let suffix = format!(":record:{record}:zone:{zone}");
        let page = &output[placement["page"].as_u64().unwrap() as usize];
        let copy = template::materialize(&document, &rows[record], Options::default()).unwrap();
        let expected: Vec<Value> = copy.document.pages[0]
            .elements
            .iter()
            .map(|element| {
                let mut element = json!(element);
                element["constraints"] = json!({"zone": zone});
                element
            })
            .collect();
        let placed: Vec<Value> = array(&page["pages"][0]["elements"])
            .iter()
            .filter(|element| text(&element["id"]).ends_with(&suffix))
            .map(|element| {
                let mut element = element.clone();
                element["id"] = json!(base_id(text(&element["id"]), &suffix));
                if let Some(story) = element.get("story").cloned() {
                    element["story"] = json!(base_id(text(&story), &suffix));
                }
                if let Some(children) = element.get("children").cloned() {
                    element["children"] = array(&children)
                        .iter()
                        .map(|child| json!(base_id(text(child), &suffix)))
                        .collect();
                }
                element
            })
            .collect();
        assert_eq!(placed.len(), page_elements, "{suffix}");
        assert_eq!(placed, expected, "{suffix}");
        for story in &copy.document.stories {
            let id = format!("{}{suffix}", story.id.as_str());
            let filled = array(&page["stories"])
                .iter()
                .find(|item| item["id"] == id)
                .unwrap_or_else(|| panic!("no story {id}"));
            let mut filled = filled.clone();
            filled["id"] = json!(story.id.as_str());
            assert_eq!(filled, json!(story), "{id}");
        }
    }
    for page in &output {
        let stories = array(&page["stories"]).len();
        let texts = array(&page["pages"][0]["elements"])
            .iter()
            .filter(|element| element["type"] == "text")
            .count();
        assert_eq!(stories, texts, "each story is shown by one frame");
    }
    let shown = json!({"records": {"indices": [0, 1]}, "zones": ["z1"]});
    let pages: Vec<Value> = serde_json::from_str(
        &mb_studio_wasm::materialize_zone_batch_v6_json(&bytes, &shown.to_string()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pages.len(),
        2,
        "the document's own records, one zone each page"
    );
    let none = json!({"records": {"rows": []}, "zones": ["z1"]});
    assert_eq!(
        mb_studio_wasm::materialize_zone_batch_v6_json(&bytes, &none.to_string()).unwrap(),
        "[]"
    );
}

/// `measure` lays each page out as `measureDocument` lays out its v5
/// projection, with the elements' ids and zones, and a layout version that
/// names the build.
#[test]
fn measure_gives_the_layout_of_the_projected_page() {
    let bytes = read(TEMPLATE);
    let document: StudioDocument = serde_json::from_slice(&bytes).unwrap();
    let measured: Value = serde_json::from_str(
        &mb_studio_wasm::measure_json(&bytes, r#"{"profile": "thermal"}"#).unwrap(),
    )
    .unwrap();
    let projected = project_page(
        &document,
        "page-1",
        "thermal",
        &ProjectOptions {
            thermal: true,
            ..ProjectOptions::default()
        },
    )
    .unwrap();
    let today: Value = serde_json::from_str(
        &mb_studio_wasm::measure_document_json(&serde_json::to_string(&projected).unwrap())
            .unwrap(),
    )
    .unwrap();
    let elements: Vec<Value> = array(&today["elements"])
        .iter()
        .map(|element| {
            let mut measured =
                json!({"element": element["sourceElementId"], "bounds": element["bounds"]});
            if let Some(zone) = element.get("zoneId") {
                measured["zone"] = zone.clone();
            }
            measured
        })
        .collect();
    assert_eq!(
        measured,
        json!({
            "pages": [{"page": "page-1", "elements": elements, "contentBounds": today["contentBounds"]}],
            "layoutVersion": mb_studio_wasm::layout_version(),
        })
    );
    assert!(array(&measured["pages"][0]["elements"]).len() >= 4);
    assert!(mb_studio_wasm::layout_version().starts_with("mb-printer-layout-v1+mb-studio-wasm-"));
    let named =
        mb_studio_wasm::measure_json(&bytes, r#"{"profile": "thermal", "pages": ["page-1"]}"#)
            .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&named).unwrap(), measured);
    for options in [
        r#"{"profile": "none"}"#,
        r#"{"profile": "thermal", "pages": ["none"]}"#,
        r#"{"profile": "thermal", "pages": ["page-1", "page-1"]}"#,
    ] {
        let error = mb_studio_wasm::measure_json(&bytes, options).unwrap_err();
        assert_eq!(error.code(), ErrorCode::RequestInvalidJson, "{options}");
    }
}

/// Without `pages`, `measure` measures the pages of the profile, in its order, when it lists
/// some, and every page of the document when it does not (story E3-04 review).
#[test]
fn measure_without_pages_measures_the_profile_s_pages() {
    let (mut design, _) = zoned();
    let mut other_page = design["pages"][0].clone();
    other_page["id"] = json!("page-2");
    other_page["elements"] = json!([]);
    other_page.as_object_mut().unwrap().remove("zones");
    design["pages"].as_array_mut().unwrap().push(other_page);
    let measured = |design: &Value| -> Vec<String> {
        let bytes = serde_json::to_vec(design).unwrap();
        validate(&bytes, Container::Flat, &DocumentLimits::default())
            .unwrap_or_else(|errors| panic!("the design: {errors:?}"));
        let result: Value = serde_json::from_str(
            &mb_studio_wasm::measure_json(&bytes, r#"{"profile": "thermal"}"#).unwrap(),
        )
        .unwrap();
        array(&result["pages"])
            .iter()
            .map(|page| text(&page["page"]).to_owned())
            .collect()
    };
    assert_eq!(measured(&design), ["page-1", "page-2"]);
    design["outputs"][0]["pages"] = json!(["page-2"]);
    assert_eq!(measured(&design), ["page-2"]);
    design["outputs"][0]["pages"] = json!(["page-2", "page-1"]);
    assert_eq!(measured(&design), ["page-2", "page-1"]);
}

/// Every element kind of the page reads in the zone batch: a text along a
/// path names its path's copy.
#[test]
fn a_text_along_a_path_names_the_copy_of_its_path() {
    let (mut design, _) = zoned();
    let elements = design["pages"][0]["elements"].as_array_mut().unwrap();
    elements.push(json!({
        "id": "curve", "type": "path",
        "commands": [{"kind": "M", "values": [0, 0]}, {"kind": "L", "values": [1, 0]}],
        "stroke": {"paint": {"type": "solid", "color": "#000000"}, "width": 250},
        "transform": {"height": 1000, "width": 10000, "x": 1000, "y": 1000},
    }));
    elements[0]["path"] = json!({"element": "curve"});
    let bytes = serde_json::to_vec(&design).unwrap();
    let request = json!({"records": {"indices": [0]}, "zones": ["z3"]});
    let output: Value = serde_json::from_str(
        &mb_studio_wasm::materialize_zone_batch_v6_json(&bytes, &request.to_string()).unwrap(),
    )
    .unwrap();
    let element = &output[0]["pages"][0]["elements"][0];
    assert_eq!(element["path"]["element"], "curve:record:0:zone:z3");
    let model: StudioDocument = serde_json::from_value(output[0].clone()).unwrap();
    assert!(matches!(
        model.pages[0].elements.last(),
        Some(Element::Path { .. })
    ));
}

/// A text whose glyphs hold more pixels than the page is refused with `render.too_large` by
/// `renderPage` and `measure`, where it stopped the module before (story E3-04 review): the
/// subtitle of `leaflet-a5`, at sizes the schema allows. The module still answers afterwards.
#[test]
fn a_glyph_larger_than_the_page_is_too_large() {
    let base = json_file("fixtures/v6/valid/leaflet-a5.json");
    for size in [3_000_000, 10_000_000, 100_000_000] {
        let mut document = base.clone();
        document["stories"][1]["defaults"]["size"] = json!(size);
        let bytes = serde_json::to_vec(&document).unwrap();
        let error = render(&bytes, "cover", &json!({"dpi": 96, "profile": "o-pdf"})).unwrap_err();
        assert_eq!(
            error.code(),
            ErrorCode::RenderTooLarge,
            "renderPage, {size}"
        );
        let error =
            mb_studio_wasm::measure_json(&bytes, r#"{"profile": "o-pdf", "pages": ["cover"]}"#)
                .unwrap_err();
        assert_eq!(error.code(), ErrorCode::RenderTooLarge, "measure, {size}");
    }
    let bytes = serde_json::to_vec(&base).unwrap();
    render(&bytes, "cover", &json!({"dpi": 96, "profile": "o-pdf"})).unwrap();
    mb_studio_wasm::measure_json(&bytes, r#"{"profile": "o-pdf", "pages": ["cover"]}"#).unwrap();
}

/// A batch page is output by the profiles that output its page (story E3-04 review): a profile
/// of every page stays as it is, one that lists the zone page among others lists it alone, and
/// one that lists only other pages goes, with `defaultOutput` when it names that profile. When
/// no profile outputs the zone page, the default profile stays, listing the batch page, as a
/// document has one profile at least.
#[test]
fn a_zone_batch_keeps_the_profiles_of_its_page() {
    let (mut design, _) = zoned();
    let mut other_page = design["pages"][0].clone();
    other_page["id"] = json!("page-2");
    other_page["elements"] = json!([]);
    other_page.as_object_mut().unwrap().remove("zones");
    design["pages"].as_array_mut().unwrap().push(other_page);
    let thermal = design["outputs"][0].clone();
    let pdf = |id: &str, pages: &[&str]| {
        json!({
            "id": id,
            "name": id,
            "kind": "pdf",
            "colour": {"space": "srgb", "spots": "process"},
            "pages": pages,
        })
    };
    let batch = |design: &Value| -> Vec<Value> {
        let bytes = serde_json::to_vec(design).unwrap();
        validate(&bytes, Container::Flat, &DocumentLimits::default())
            .unwrap_or_else(|errors| panic!("the design: {errors:?}"));
        let row = json!({"name": "A", "price": "1", "qty": "1"});
        let request = json!({"records": {"rows": [row]}, "zones": ["z1"]});
        let output: Vec<Value> = serde_json::from_str(
            &mb_studio_wasm::materialize_zone_batch_v6_json(&bytes, &request.to_string()).unwrap(),
        )
        .unwrap();
        for page in &output {
            let bytes = serde_json::to_vec(page).unwrap();
            validate(&bytes, Container::Flat, &DocumentLimits::default())
                .unwrap_or_else(|errors| panic!("the batch page: {errors:?}"));
        }
        output
    };

    design["outputs"] = json!([
        thermal,
        pdf("both", &["page-2", "page-1"]),
        pdf("other", &["page-2"]),
    ]);
    design["defaultOutput"] = json!("other");
    let output = batch(&design);
    assert_eq!(
        output[0]["outputs"],
        json!([thermal, pdf("both", &["page-1"])])
    );
    assert!(output[0].get("defaultOutput").is_none());
    design["defaultOutput"] = json!("both");
    assert_eq!(batch(&design)[0]["defaultOutput"], "both");

    // No profile outputs the zone page: the default one stays, else the first.
    design["outputs"] = json!([pdf("first", &["page-2"]), pdf("second", &["page-2"])]);
    design["defaultOutput"] = json!("second");
    let output = batch(&design);
    assert_eq!(output[0]["outputs"], json!([pdf("second", &["page-1"])]));
    assert_eq!(output[0]["defaultOutput"], "second");
    design.as_object_mut().unwrap().remove("defaultOutput");
    let output = batch(&design);
    assert_eq!(output[0]["outputs"], json!([pdf("first", &["page-1"])]));
    assert!(output[0].get("defaultOutput").is_none());
}

/// A page whose RGBA would be over the 128 MiB of an output is refused before it is drawn (story
/// E3-04 review): the A5 leaflet at 1,200 dpi, 69 megapixels, which the canvas limit of 100
/// megapixels lets through.
#[test]
fn a_page_over_the_output_limit_is_refused_before_it_is_drawn() {
    let bytes = read("fixtures/v6/valid/leaflet-a5.json");
    let started = std::time::Instant::now();
    let error = render(&bytes, "cover", &json!({"dpi": 1200, "profile": "o-pdf"})).unwrap_err();
    assert_eq!(error.code(), ErrorCode::RenderTooLarge);
    assert_eq!(error.text(), "RGBA page exceeds processing limit");
    // Drawing it first took 2.4 s in a debug build.
    let took = started.elapsed();
    assert!(took.as_millis() < 1000, "{took:?}");
}

/// A shrink-to-fit text far larger than its box starts shrinking at the box's height, instead of
/// shaping the text once per dot from its own size (story E3-04 review): the title of
/// `leaflet-a5`, 160 characters at 100 m, renders and measures within seconds.
#[test]
fn a_huge_shrink_to_fit_text_shrinks_quickly() {
    let mut document = json_file("fixtures/v6/valid/leaflet-a5.json");
    document["stories"][0]["defaults"]["size"] = json!(100_000_000);
    document["stories"][0]["text"] = json!("Spring workshop ".repeat(10));
    let bytes = serde_json::to_vec(&document).unwrap();
    let started = std::time::Instant::now();
    render(&bytes, "cover", &json!({"dpi": 96, "profile": "o-pdf"})).unwrap();
    mb_studio_wasm::measure_json(&bytes, r#"{"profile": "o-pdf", "pages": ["cover"]}"#).unwrap();
    // 0.3 s in a debug build, 19 s before.
    let took = started.elapsed();
    assert!(took.as_secs() < 5, "{took:?}");
}

/// A document whose numbers the model types hold but the schema refuses is refused by every v6
/// function before the v5 code computes with them: the documents of the review of story E3-04,
/// with which a debug build overflowed and a release build ran for 9 to 20 seconds or more. A
/// number beyond 2^53 is not I-JSON (`request.invalid_json`); one within it but outside the
/// schema's range is `document.invalid` at its field.
#[test]
fn a_document_the_schema_refuses_is_refused_at_once() {
    const LEAFLET: &str = "fixtures/v6/valid/leaflet-a5.json";
    const STICKER: &str = "fixtures/v6/valid/sticker-print-and-cut.json";
    let colours = golden_path("colours");
    let elements = golden_path("elements");
    // A document, the values set in it, and the field the schema refuses (none: not I-JSON).
    type Case<'a> = (&'a str, &'a [(&'a str, Value)], Option<&'a str>);
    let cases: [Case; 7] = [
        (
            LEAFLET,
            &[("/stories/0/defaults/size", json!(i64::MAX))],
            None,
        ),
        (
            LEAFLET,
            &[
                ("/stories/0/defaults/size", json!(1_i64 << 31)),
                ("/pages/0/elements/4/commands/0/values/1", json!(1001)),
            ],
            Some("/stories/0/defaults/size"),
        ),
        (
            &colours,
            &[
                ("/pages/0/elements/2/transform/width", json!(i64::MAX)),
                ("/pages/0/elements/2/stroke/width", json!(1_i64 << 32)),
                ("/pages/0/elements/6/cornerRadius", json!(i64::MIN)),
            ],
            None,
        ),
        (
            &colours,
            &[("/pages/0/elements/2/stroke/width", json!(1_i64 << 32))],
            Some("/pages/0/elements/2/stroke/width"),
        ),
        (
            &colours,
            &[("/pages/0/elements/6/cornerRadius", json!(-1))],
            Some("/pages/0/elements/6/cornerRadius"),
        ),
        (
            STICKER,
            &[("/pages/0/elements/3/transform/width", json!(1_i64 << 32))],
            Some("/pages/0/elements/3/transform/width"),
        ),
        (
            &elements,
            &[("/pages/0/elements/3/transform/height", json!(i64::MAX))],
            None,
        ),
    ];
    for (path, changes, field) in cases {
        let mut document = json_file(path);
        for (pointer, value) in changes {
            *document.pointer_mut(pointer).unwrap() = value.clone();
        }
        let bytes = serde_json::to_vec(&document).unwrap();
        let page = text(&document["pages"][0]["id"]);
        let profile = text(&document["outputs"][0]["id"]);
        let row = r#"{"name": "n"}"#;
        let zones = r#"{"recordCount": 1, "zones": ["z"]}"#;
        let started = std::time::Instant::now();
        let errors = [
            render(&bytes, page, &json!({"dpi": 203, "profile": profile})).map(|_| String::new()),
            mb_studio_wasm::measure_json(&bytes, &json!({"profile": profile}).to_string()),
            mb_studio_wasm::materialize_json(
                &bytes,
                &format!(r#"{{"records": {{"rows": [{row}]}}}}"#),
            ),
            mb_studio_wasm::plan_zone_batch_v6_json(&bytes, zones),
            mb_studio_wasm::materialize_zone_batch_v6_json(
                &bytes,
                &format!(r#"{{"records": {{"rows": [{row}]}}, "zones": ["z"]}}"#),
            ),
            mb_studio_wasm::fields_json(&bytes),
            mb_studio_wasm::resolve_record_json(&bytes, row, "{}"),
        ];
        for (call, result) in errors.into_iter().enumerate() {
            let error = result.unwrap_err();
            match field {
                None => {
                    assert_eq!(
                        error.code(),
                        ErrorCode::RequestInvalidJson,
                        "{path} call {call}"
                    );
                    assert_eq!(error.text(), "The document is not I-JSON.");
                }
                Some(field) => {
                    assert_eq!(
                        error.code(),
                        ErrorCode::DocumentInvalid,
                        "{path} call {call}"
                    );
                    assert!(
                        error
                            .text()
                            .starts_with("document does not match the v6 schema: "),
                        "{}",
                        error.text()
                    );
                    assert_eq!(
                        error.details().field.as_deref(),
                        Some(field),
                        "{path} call {call}"
                    );
                }
            }
        }
        // The seven calls in a debug build take a few milliseconds.
        let took = started.elapsed();
        assert!(took.as_secs() < 2, "{path}: {took:?}");
    }
}

/// Story E3-21: a valid document that the v5 code cannot draw yet is `render.unsupported`, at the
/// element or the page's background, in every v6 function that draws a page, and never
/// `document.invalid`, whose message says the file is broken: a stroke or a page background that
/// is not a solid paint, a text frame with an inset, justified text, and a paragraph whose
/// alignment or line height differs from its story's defaults.
#[test]
fn what_v5_cannot_draw_yet_is_render_unsupported() {
    const LABEL: &str = "fixtures/v6/valid/label-thermal.json";
    let gradient = json!({"type": "linear", "stops": [
        {"offset": 0, "color": "#000000"},
        {"offset": 1000, "color": "#ffffff"},
    ]});
    // The values set in the document, and the field the error names.
    type Case<'a> = (&'a str, &'a [(&'a str, Value)], &'a str);
    let cases: [Case; 6] = [
        (
            "a stroke that is not a solid paint",
            &[("/pages/0/elements/0/stroke/paint", gradient.clone())],
            "/pages/0/elements/0",
        ),
        (
            "a page background that is not a solid paint",
            &[("/pages/0/background", gradient.clone())],
            "/pages/0/background",
        ),
        (
            "a text frame with an inset",
            &[("/pages/0/elements/2/inset", json!(500))],
            "/pages/0/elements/2",
        ),
        (
            "justified text",
            &[("/stories/0/defaults/align", json!("justify"))],
            "/pages/0/elements/2",
        ),
        (
            "a paragraph aligned apart from its story",
            &[("/stories/0/paragraphs", json!([{"align": "left"}]))],
            "/pages/0/elements/2",
        ),
        (
            "a paragraph with a line height of its own",
            &[("/stories/0/paragraphs", json!([{}, {"lineHeight": 1500}]))],
            "/pages/0/elements/2",
        ),
    ];
    let options = json!({"dpi": 203, "profile": "o-m110"}).to_string();
    for (name, values, field) in cases {
        let mut document = json_file(LABEL);
        for (pointer, value) in values {
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            document
                .pointer_mut(parent)
                .unwrap_or_else(|| panic!("{name}: no {parent}"))
                .as_object_mut()
                .unwrap()
                .insert(key.to_owned(), value.clone());
        }
        let bytes = serde_json::to_vec(&document).unwrap();
        if let Err(errors) = validate(&bytes, Container::Flat, &DocumentLimits::default()) {
            panic!("{name}: the document is not valid: {errors:?}");
        }
        let refusals = [
            (
                "renderPage",
                render(&bytes, "p1", &json!({"dpi": 203, "profile": "o-m110"})).err(),
            ),
            (
                "renderMonoPageV6",
                mb_studio_wasm::render_mono_page_v6(&bytes, "p1", &options).err(),
            ),
            (
                "measure",
                mb_studio_wasm::measure_json(&bytes, r#"{"profile": "o-m110"}"#).err(),
            ),
            (
                "exportDocument",
                mb_studio_wasm::export_document(
                    &bytes,
                    r#"{"format": "png", "profile": "o-m110"}"#,
                )
                .err(),
            ),
            (
                "projectForPrint",
                mb_studio_wasm::project_for_print_json(&bytes, "o-m110", "{}").err(),
            ),
        ];
        for (call, error) in refusals {
            let error = error.unwrap_or_else(|| panic!("{name}: {call} draws it"));
            assert_eq!(error.code(), ErrorCode::RenderUnsupported, "{name}: {call}");
            assert_eq!(
                error.details().field.as_deref(),
                Some(field),
                "{name}: {call}"
            );
            assert_eq!(
                error.message(),
                "This design is valid, but part of it cannot be previewed or printed until a \
                 later update draws it."
            );
        }
    }
}
