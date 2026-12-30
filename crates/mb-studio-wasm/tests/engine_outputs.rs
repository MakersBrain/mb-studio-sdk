// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-05: the outputs of a v6 document, natively.
//!
//! - The batch PDF and the sheet PDF of the `template` golden filled with
//!   three records equal, byte for byte, the PDFs that today's editor gets
//!   from the module for the corpus's v5 `template` file with the same
//!   records: `fixtures/engine-outputs-today.json` holds the v5 documents
//!   the editor's adapter sent `renderBatchPdf` and `buildSheetPdf`, and the
//!   SHA-256 of what they returned, which this test renders natively again
//!   (`scripts/generate_outputs_today_fixture.ts` writes the file from an
//!   mb-studio checkout).
//! - A PDF export through a `pdf` profile without `dpi` draws its page at
//!   300 dpi.
//! - Each converted golden whose thermal record is its v5 raster exports
//!   through its thermal profile, without records, the PNG `renderPng` and
//!   the PDF `renderBatchPdf` write of its `thermal-input` document.
//! - `planSheetV6` gives the plan of the v5 `planSheet` for the same layout,
//!   but the layout's id.
//! - An SVG export (story E4-29) is the SVG the crate writes for the page's
//!   scene, a frame that mixes the bitmap face with an outline face
//!   included (story E4-51).
//!
//! `calls` of `fixtures/engine-outputs.json` record the SHA-256 of what each
//! of a few calls returns natively, and an export's notices (story E4-24),
//! none today, for the Node and Chromium runs to compare with the module's,
//! and `documents` the documents they read: the
//! `template` golden with a third record, a `label-sheet` profile and a
//! `pdf` profile without `dpi`, which this test holds to the golden. Run
//! with `UPDATE_ENGINE_OUTPUTS=1` to rewrite the documents and the SHA-256s
//! after a change that is meant to change them.
use mb_studio_render::store::sha256_hex;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const FILE: &str = "fixtures/engine-outputs.json";
const TODAY: &str = "fixtures/engine-outputs-today.json";
const UPDATE: &str = "UPDATE_ENGINE_OUTPUTS";
const CORPUS: &str = "tools/convert-v5/fixtures/expected";
const V5_CORPUS: &str = "tools/convert-v5/fixtures/v5";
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

/// The `label-sheet` profile of the documents: A4 with 3 x 12 labels of
/// 60 x 22 mm, from slot 1, the grid of today's sheet in
/// `fixtures/engine-outputs-today.json`, and the thermal profile's raster
/// settings.
fn sheet_profile() -> Value {
    json!({
        "id": "sheet",
        "name": "A4, 3 x 12 labels of 60 x 22 mm",
        "kind": "label-sheet",
        "colour": { "space": "mono" },
        "raster": { "dither": "auto", "threshold": 128 },
        "imposition": {
            "firstSlot": 1,
            "fillOrder": "row-major",
            "sheet": {
                "kind": "grid",
                "paperWidth": 210_000,
                "paperHeight": 297_000,
                "rows": 12,
                "columns": 3,
                "labelWidth": 60_000,
                "labelHeight": 22_000,
                "marginLeft": 10_000,
                "marginTop": 5_500,
                "gapX": 5_000,
                "gapY": 2_000
            }
        }
    })
}

/// A `pdf` profile without `dpi`.
fn pdf_profile() -> Value {
    json!({
        "id": "pdf",
        "name": "PDF",
        "kind": "pdf",
        "colour": { "space": "srgb" }
    })
}

/// The `template` golden with the third record of today's PDFs and the two
/// profiles.
fn template_document() -> Value {
    let mut document = json_file(TEMPLATE);
    let third = json_file(TODAY)["third"].clone();
    document["data"]["records"]
        .as_array_mut()
        .unwrap()
        .push(third);
    document["outputs"]
        .as_array_mut()
        .unwrap()
        .extend([sheet_profile(), pdf_profile()]);
    document
}

fn template_bytes() -> Vec<u8> {
    serde_json::to_vec(&template_document()).unwrap()
}

/// The bytes of an export, which has no notice: today's export writes the
/// pages v5 prints and embeds no font (story E4-24).
fn export(document: &[u8], request: &Value) -> Vec<u8> {
    let file = mb_studio_wasm::export_document(document, &request.to_string())
        .unwrap_or_else(|error| panic!("{request}: {}", error.text()));
    assert_eq!(file.notices, [], "{request}");
    file.bytes
}

/// The arguments of a call: `{"$file": path}` the file's bytes,
/// `{"$document": name}` the JSON of a document of `documents`, `{"$json":
/// value}` the value's JSON text, a string itself.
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

/// What a call of the fixture returns natively: the bytes of an export with
/// its wire notices (story E4-24), the UTF-8 of a plan without.
fn call(fixture: &Value, case: &Value) -> (Vec<u8>, Option<Value>) {
    let args: Vec<Arg> = case["args"]
        .as_array()
        .unwrap()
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
        "exportDocument" => mb_studio_wasm::export_document(bytes(0), string(1)).map(|file| {
            let notices = file
                .notices
                .iter()
                .map(|notice| serde_json::from_str(&notice.wire_json()).unwrap())
                .collect();
            (file.bytes, Some(Value::Array(notices)))
        }),
        "planSheetV6" => {
            mb_studio_wasm::plan_sheet_v6_json(string(0)).map(|plan| (plan.into_bytes(), None))
        }
        other => panic!("{name}: no export {other}"),
    };
    result.unwrap_or_else(|error| panic!("{name}: {}", error.text()))
}

/// The fixture as the update writes it: its members in the order of its
/// description, each object's keys in byte order.
fn written(fixture: &Value) -> String {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct File<'a> {
        spdx_license: &'a Value,
        description: &'a Value,
        documents: &'a Value,
        calls: &'a Value,
    }
    let file = File {
        spdx_license: &fixture["spdxLicense"],
        description: &fixture["description"],
        documents: &fixture["documents"],
        calls: &fixture["calls"],
    };
    serde_json::to_string_pretty(&file).unwrap() + "\n"
}

/// The documents are the golden with the third record and the two
/// profiles, and each call returns what its SHA-256 records. With
/// `UPDATE_ENGINE_OUTPUTS=1`, the test writes them instead.
#[test]
fn the_fixture_matches_the_golden_and_the_calls() {
    let path = workspace().join(FILE);
    let mut fixture: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let update = std::env::var_os(UPDATE).is_some();
    if update {
        fixture["documents"]["template"] = template_document();
    }
    assert_eq!(
        fixture["documents"]["template"],
        template_document(),
        "the template document of {FILE}"
    );
    let calls = fixture["calls"].clone();
    let mut problems = Vec::new();
    for (index, case) in calls.as_array().unwrap().iter().enumerate() {
        let (bytes, notices) = call(&fixture, case);
        let digest = sha256_hex(&bytes);
        if update {
            fixture["calls"][index]["sha256"] = digest.into();
            if let Some(notices) = notices {
                fixture["calls"][index]["notices"] = notices;
            }
            continue;
        }
        if case["sha256"] != digest.as_str() {
            problems.push(format!("{}: {digest}", text(&case["name"])));
        }
        if case.get("notices") != notices.as_ref() {
            problems.push(format!(
                "{}: the notices are {notices:?}",
                text(&case["name"])
            ));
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

/// Story E3-05's first criterion: the batch PDF and the sheet PDF of the
/// `template` golden with three records equal, byte for byte, the PDFs
/// today's adapter writes from the same v5 document. The PDFs have no
/// creation metadata, so nothing is left out of the comparison.
#[test]
fn the_batch_and_sheet_pdfs_of_the_template_golden_equal_todays() {
    let today = json_file(TODAY);
    let document = template_bytes();
    let records = json!({ "indices": [0, 1, 2] });

    let batch = &today["batch"];
    assert_eq!(batch["documents"].as_array().unwrap().len(), 3);
    let expected = mb_studio_wasm::render_batch_pdf(&batch["documents"].to_string()).unwrap();
    assert_eq!(
        sha256_hex(&expected),
        text(&batch["sha256"]),
        "renderBatchPdf of today's documents, natively, is the PDF the module gave the editor"
    );
    let actual = export(
        &document,
        &json!({ "format": "pdf", "profile": "thermal", "records": records }),
    );
    assert_eq!(count(&actual, "/Type /Page "), 3);
    assert!(actual == expected, "the batch PDF differs from today's");

    let sheet = &today["sheet"];
    assert_eq!(sheet["options"], json!({ "firstSlot": 1, "dpi": 300 }));
    let expected = mb_studio_wasm::build_sheet_pdf_json(
        &sheet["documents"].to_string(),
        &sheet["layout"].to_string(),
        &sheet["options"].to_string(),
    )
    .unwrap();
    assert_eq!(
        sha256_hex(&expected),
        text(&sheet["sha256"]),
        "buildSheetPdf of today's documents, natively, is the PDF the module gave the editor"
    );
    let actual = export(
        &document,
        &json!({ "format": "pdf", "profile": "sheet", "records": records }),
    );
    assert!(actual == expected, "the sheet PDF differs from today's");
    // The request's first slot is the profile's.
    let same = export(
        &document,
        &json!({ "format": "pdf", "profile": "sheet", "records": records, "firstSlot": 1 }),
    );
    assert!(same == expected);
    // The grid of the profile is today's layout, read from micrometres.
    let plan: Value = serde_json::from_str(
        &mb_studio_wasm::plan_sheet_v6_json(
            &json!({
                "itemCount": 3,
                "label": { "width": 60_000, "height": 22_000 },
                "imposition": sheet_profile()["imposition"],
            })
            .to_string(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut today_plan: Value = serde_json::from_str(
        &mb_studio_wasm::plan_sheet_json(
            &json!({ "itemCount": 3, "labelWidthUm": 60_000, "labelHeightUm": 22_000 }).to_string(),
            &sheet["layout"].to_string(),
            &sheet["options"].to_string(),
        )
        .unwrap(),
    )
    .unwrap();
    today_plan["layout"]["id"] = "grid".into();
    assert_eq!(plan, today_plan);
}

fn count(bytes: &[u8], needle: &str) -> usize {
    bytes
        .windows(needle.len())
        .filter(|window| *window == needle.as_bytes())
        .count()
}

/// The `/Width` and `/Height` of each image of a PDF the module writes.
fn image_sizes(pdf: &[u8]) -> Vec<(u32, u32)> {
    let text = String::from_utf8_lossy(pdf);
    text.match_indices("/Subtype /Image /Width ")
        .map(|(at, matched)| {
            let mut words = text[at + matched.len()..].split_whitespace();
            let width = words.next().unwrap().parse().unwrap();
            assert_eq!(words.next(), Some("/Height"));
            let height = words.next().unwrap().parse().unwrap();
            (width, height)
        })
        .collect()
}

/// Story E3-05's fourth criterion: a PDF export through a `pdf` profile
/// without `dpi` draws its page at 300 dpi; through the thermal profile, at
/// its 203 dpi.
#[test]
fn a_pdf_profile_without_dpi_exports_at_300_dpi() {
    let document = template_bytes();
    let pdf = export(&document, &json!({ "format": "pdf", "profile": "pdf" }));
    // 60 x 22 mm at 300 dpi: 708.66 and 259.84 dots, rounded.
    assert_eq!(image_sizes(&pdf), [(709, 260)]);
    let thermal = export(&document, &json!({ "format": "pdf", "profile": "thermal" }));
    // At 203 dpi: 479.53 and 175.83 dots.
    assert_eq!(image_sizes(&thermal), [(480, 176)]);
    // Each record's page, `copies` times.
    let copies = export(
        &document,
        &json!({ "format": "pdf", "profile": "pdf", "records": { "indices": [2, 0] }, "copies": 2 }),
    );
    assert_eq!(image_sizes(&copies), [(709, 260); 4]);
    let filled = |record: usize| {
        export(
            &document,
            &json!({ "format": "pdf", "profile": "pdf", "records": { "indices": [record] } }),
        )
    };
    let (gamma, alpha) = (filled(2), filled(0));
    assert_ne!(gamma, alpha);
    let both = mb_studio_wasm::render_batch_pdf(&json!([]).to_string());
    assert!(both.is_err(), "an empty batch is refused");
    // The sheets of a label-sheet profile without dpi are 300 dpi too: A4 is
    // 2480 x 3508 dots.
    let sheet = export(&document, &json!({ "format": "pdf", "profile": "sheet" }));
    assert_eq!(image_sizes(&sheet), [(2480, 3508)]);
}

/// The labels of a sheet are projected at the dpi of the document's
/// `thermal` profile, else at the sheet's dpi: a document without a
/// `thermal` profile writes the sheet of one whose `thermal` profile is at
/// the sheet's 300 dpi, which is not the sheet of the golden's 203 dpi.
#[test]
fn a_sheet_without_a_thermal_profile_projects_its_labels_at_the_sheet_dpi() {
    let request =
        json!({ "format": "pdf", "profile": "sheet", "records": { "indices": [0, 1, 2] } });
    let sheet = |document: &Value| export(&serde_json::to_vec(document).unwrap(), &request);
    let mut without = template_document();
    without["outputs"]
        .as_array_mut()
        .unwrap()
        .retain(|profile| profile["kind"] != "thermal");
    let mut at_300 = template_document();
    assert_eq!(at_300["outputs"][0]["kind"], "thermal");
    at_300["outputs"][0]["dpi"] = 300.into();
    let fallback = sheet(&without);
    assert!(
        fallback == sheet(&at_300),
        "the labels are not projected at the sheet's dpi"
    );
    assert!(fallback != sheet(&template_document()));
}

/// A page of a record that does not project names the record: `item` is its
/// index in the request, as for a record that does not fill.
#[test]
fn a_page_that_does_not_project_names_its_record() {
    let document = template_bytes();
    // More bytes than a QR code holds: the projection refuses the second
    // record's page.
    let long = "x".repeat(3000);
    let rows = json!([
        { "name": "Alpha", "price": "1.00", "qty": "1" },
        { "name": long, "price": "2.00", "qty": "1" }
    ]);
    for (profile, format) in [("thermal", "pdf"), ("sheet", "pdf")] {
        let request = json!({ "format": format, "profile": profile, "records": { "rows": rows } });
        let error = mb_studio_wasm::export_document(&document, &request.to_string()).unwrap_err();
        assert!(
            error.code().as_str().starts_with("render.qr"),
            "{profile}: {}",
            error.text()
        );
        assert_eq!(error.details().item, Some(1), "{profile}");
    }
    // A stored record is named by its place in the request, not in the
    // document.
    let mut stored = template_document();
    stored["data"]["records"][0]["name"] = long.into();
    let error = mb_studio_wasm::export_document(
        &serde_json::to_vec(&stored).unwrap(),
        &json!({ "format": "pdf", "profile": "thermal", "records": { "indices": [1, 0] } })
            .to_string(),
    )
    .unwrap_err();
    assert_eq!(error.details().item, Some(1));
}

/// A PNG takes the request's dpi, else the profile's, else 300; one page of
/// one record.
#[test]
fn a_png_export_takes_the_requests_dpi_then_the_profiles() {
    let document = template_bytes();
    let size = |request: Value| {
        let png = export(&document, &request);
        let image = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
        (image.width(), image.height())
    };
    assert_eq!(
        size(json!({ "format": "png", "profile": "thermal" })),
        (480, 176)
    );
    assert_eq!(
        size(json!({ "format": "png", "profile": "thermal", "dpi": 300 })),
        (709, 260)
    );
    assert_eq!(
        size(json!({ "format": "png", "profile": "pdf" })),
        (709, 260)
    );
    assert_eq!(
        size(
            json!({ "format": "png", "profile": "pdf", "dpi": 150, "records": { "indices": [1] } })
        ),
        (354, 130)
    );
    for refused in [
        json!({ "format": "png", "profile": "thermal", "records": { "indices": [0, 1] } }),
        json!({ "format": "png", "profile": "thermal", "copies": 2 }),
        json!({ "format": "pdf", "profile": "thermal", "dpi": 300 }),
        json!({ "format": "pdf", "profile": "thermal", "firstSlot": 1 }),
        json!({ "format": "pdf", "profile": "thermal", "pages": [] }),
        json!({ "format": "pdf", "profile": "absent" }),
    ] {
        let error = mb_studio_wasm::export_document(&document, &refused.to_string()).unwrap_err();
        assert_eq!(error.code().as_str(), "request.invalid_json", "{refused}");
    }
    let error = mb_studio_wasm::export_document(
        &document,
        &json!({ "format": "cut", "profile": "thermal" }).to_string(),
    )
    .unwrap_err();
    assert_eq!(error.code().as_str(), "export.unsupported");
    assert_eq!(error.message(), "This export format is not available yet.");
}

/// Each converted golden whose thermal record is its v5 raster (all but
/// `images` and `image-crop-small`, E1 question 4, and `colours`, `elements`
/// and `media-continuous-fit`, story E3-52) exports through its thermal
/// profile the PNG of `renderPng` and the PDF of `renderBatchPdf` of its
/// `thermal-input` document, the document today's editor prints.
#[test]
fn each_converted_golden_exports_what_its_thermal_input_renders() {
    let mut names: Vec<String> = fs::read_dir(workspace().join(CORPUS))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".mbs.json").map(str::to_owned))
        .collect();
    names.sort();
    assert_eq!(names.len(), 18);
    let mut compared = 0;
    for name in names {
        let record = json_file(&format!("{CORPUS}/{name}.thermal.json"));
        if record.get("v6").is_some() {
            continue;
        }
        let document = read(&format!("{CORPUS}/{name}.mbs.json"));
        let profile =
            text(&json_file(&format!("{CORPUS}/{name}.mbs.json"))["outputs"][0]["id"]).to_owned();
        let input =
            String::from_utf8(read(&format!("{V5_CORPUS}/{name}.thermal-input.json"))).unwrap();
        let png = export(&document, &json!({ "format": "png", "profile": profile }));
        assert!(
            png == mb_studio_wasm::render_png(&input).unwrap(),
            "{name}: the PNG differs from renderPng of its thermal input"
        );
        let pdf = export(&document, &json!({ "format": "pdf", "profile": profile }));
        assert!(
            pdf == mb_studio_wasm::render_batch_pdf(&format!("[{input}]")).unwrap(),
            "{name}: the PDF differs from renderBatchPdf of its thermal input"
        );
        compared += 1;
    }
    assert_eq!(compared, 13);
}

/// `planSheetV6` gives the plan of the v5 `planSheet` for the same layout,
/// grid or explicit, in either fill order, from any first slot, but the
/// layout's id, which is the sheet's kind; and its refusals.
#[test]
fn plan_sheet_v6_gives_the_v5_plan() {
    let grid = |order: &str, first: u64| {
        json!({
            "firstSlot": first,
            "fillOrder": order,
            "sheet": {
                "kind": "grid", "paperWidth": 100_000, "paperHeight": 80_000, "rows": 3, "columns": 2,
                "labelWidth": 40_000, "labelHeight": 20_000, "marginLeft": 5_000, "marginTop": 4_000,
                "gapX": 3_000, "gapY": 2_000
            }
        })
    };
    let v5_grid = |order: &str| {
        json!({
            "kind": "grid", "id": "grid", "paperWidthUm": 100_000, "paperHeightUm": 80_000, "rows": 3,
            "columns": 2, "labelWidthUm": 40_000, "labelHeightUm": 20_000, "marginLeftUm": 5_000,
            "marginTopUm": 4_000, "gapXUm": 3_000, "gapYUm": 2_000, "fillOrder": order
        })
    };
    let slots = [(0, 0), (50_000, 0), (0, 30_000)];
    let explicit = |order: &str, first: u64| {
        json!({
            "firstSlot": first,
            "fillOrder": order,
            "sheet": {
                "kind": "explicit", "paperWidth": 100_000, "paperHeight": 80_000,
                "slots": slots.map(|(x, y)| json!({ "x": x, "y": y, "width": 40_000, "height": 20_000 }))
            }
        })
    };
    let v5_explicit = json!({
        "kind": "explicit", "id": "explicit", "paperWidthUm": 100_000, "paperHeightUm": 80_000,
        "slots": slots.map(|(x, y)| json!({ "xUm": x, "yUm": y, "widthUm": 40_000, "heightUm": 20_000 }))
    });
    let plan = |imposition: &Value, items: u32, dpi: Option<u16>| {
        let mut request = json!({
            "itemCount": items,
            "label": { "width": 40_000, "height": 20_000 },
            "imposition": imposition,
        });
        if let Some(dpi) = dpi {
            request["dpi"] = dpi.into();
        }
        mb_studio_wasm::plan_sheet_v6_json(&request.to_string())
    };
    let v5 = |layout: &Value, items: u32, first: u64, dpi: u16| {
        mb_studio_wasm::plan_sheet_json(
            &json!({ "itemCount": items, "labelWidthUm": 40_000, "labelHeightUm": 20_000 })
                .to_string(),
            &layout.to_string(),
            &json!({ "firstSlot": first, "dpi": dpi }).to_string(),
        )
    };
    for (items, first) in [(1, 0), (5, 2), (13, 5)] {
        for order in ["row-major", "column-major"] {
            assert_eq!(
                plan(&grid(order, first), items, None).unwrap(),
                v5(&v5_grid(order), items, first, 300).unwrap(),
                "{order}, {items} items from slot {first}"
            );
            // An explicit sheet keeps its slots' order, whatever the fill
            // order, as a v5 explicit layout has none.
            if first < 3 {
                assert_eq!(
                    plan(&explicit(order, first), items, Some(600)).unwrap(),
                    v5(&v5_explicit, items, first, 600).unwrap(),
                    "explicit, {order}, {items} items from slot {first}"
                );
            }
        }
    }
    let code =
        |result: Result<String, mb_studio_wasm::StudioError>| result.unwrap_err().code().as_str();
    assert_eq!(
        code(plan(&grid("row-major", 6), 1, None)),
        "sheet.invalid_first_slot"
    );
    assert_eq!(
        code(plan(&grid("row-major", 0), 0, None)),
        "sheet.empty_job"
    );
    assert_eq!(
        code(plan(&grid("row-major", 0), 1001, None)),
        "request.too_many_documents"
    );
    assert_eq!(
        code(plan(
            &json!({ "sheet": { "preset": "a4-4up-a6" } }),
            1,
            None
        )),
        "request.invalid_json"
    );
    let mut wide = grid("row-major", 0);
    wide["sheet"]["columns"] = 3.into();
    assert_eq!(code(plan(&wide, 1, None)), "sheet.slot_outside_paper");
    let mut overlapping = explicit("row-major", 0);
    overlapping["sheet"]["slots"][1]["x"] = 30_000.into();
    assert_eq!(code(plan(&overlapping, 1, None)), "sheet.overlapping_slots");
    let small = json!({
        "itemCount": 1, "label": { "width": 30_000, "height": 20_000 }, "imposition": grid("row-major", 0)
    });
    assert_eq!(
        code(mb_studio_wasm::plan_sheet_v6_json(&small.to_string())),
        "sheet.label_size_mismatch"
    );
}

/// Story E4-51 after story E4-29: the SVG export of the `text` golden,
/// whose `runs` frame mixes the bitmap face with an outline face, through
/// its thermal profile, is the crate's SVG of the page's scene, in which
/// that frame draws both its glyph runs and its cells.
#[test]
fn an_svg_export_draws_a_frame_that_mixes_the_bitmap_face_with_an_outline_face() {
    use mb_studio_render::backend::svg::{SvgSources, write_svg};
    use mb_studio_render::layout::TextEngine;
    use mb_studio_render::model::{Container, DocumentLimits, validate_value};
    use mb_studio_render::scene::{Item, SceneOptions, build_page_by_id};
    use std::cell::RefCell;

    let path = format!("{CORPUS}/text.mbs.json");
    let svg = String::from_utf8(export(
        &read(&path),
        &json!({ "format": "svg", "profile": "thermal" }),
    ))
    .unwrap();
    let value = json_file(&path);
    let index = value["pages"][0]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .position(|element| element["id"] == "runs")
        .unwrap();
    let document = validate_value(value, Container::Flat, &DocumentLimits::default()).unwrap();
    let engine = RefCell::new(TextEngine::new());
    let options = SceneOptions {
        text: Some(&engine),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&document, "page-1", "thermal", &options).unwrap();
    let mixed = scene
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Group(group) if group.element == Some(index) => Some(group),
            _ => None,
        })
        .flat_map(|group| &group.items)
        .collect::<Vec<_>>();
    assert!(mixed.iter().any(|item| matches!(item, Item::GlyphRun(_))));
    assert!(mixed.iter().any(|item| matches!(item, Item::BitmapText(_))));
    let engine = engine.borrow();
    let mut sources = SvgSources::new(&document);
    sources.text = Some(&engine);
    assert_eq!(svg, write_svg(&scene, &sources).unwrap());
}

/// Story E4-29, task 5: `svg` is no longer refused. An SVG export of one
/// page of one record is the page's scene through the profile, laid out
/// with the module's text engine and written by `backend::svg`: the same
/// bytes the crate writes for the filled document, its QR code's data the
/// record's and its template expression the document's. Through a thermal
/// profile the scene has the profile's dpi. An SVG of more than one page,
/// record or copy, or with a `dpi` or a `firstSlot`, is refused, and a code
/// that does not encode is `render.barcode` at its element.
#[test]
fn an_svg_export_writes_the_page_s_scene() {
    use mb_studio_render::backend::svg::{SvgSources, write_svg};
    use mb_studio_render::layout::TextEngine;
    use mb_studio_render::model::{Container, DocumentLimits, validate_value};
    use mb_studio_render::scene::{SceneOptions, build_page_by_id};
    use mb_studio_render::template as templates;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    let document = template_bytes();
    let svg = export(
        &document,
        &json!({ "format": "svg", "profile": "pdf", "records": { "indices": [1] } }),
    );
    let svg = String::from_utf8(svg).unwrap();
    assert!(
        svg.starts_with(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" \
             xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"60mm\" height=\"22mm\" \
             viewBox=\"0 0 60 22\">"
        ),
        "{svg}"
    );
    assert!(
        svg.contains(
            "data-mb=\"qr\" data-mb-data=\"Beta\" data-mb-template=\"{{name}}\" \
             data-mb-error-correction=\"M\" data-mb-quiet-zone=\"4\" data-mb-fit-to-box=\"true\""
        ),
        "{svg}"
    );
    for absent in ["<text", "<script", "href=\"http"] {
        assert!(!svg.contains(absent), "{absent}");
    }

    // The crate's own SVG of the document filled with the record.
    let stored = validate_value(
        template_document(),
        Container::Flat,
        &DocumentLimits::default(),
    )
    .unwrap();
    let record: BTreeMap<String, String> =
        serde_json::from_value(template_document()["data"]["records"][1].clone()).unwrap();
    let options = templates::Options {
        locale: "en",
        current_date: "1970-01-01",
    };
    let filled = templates::materialize(&stored, &record, options)
        .unwrap()
        .document;
    let engine = RefCell::new(TextEngine::new());
    let options = SceneOptions {
        text: Some(&engine),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&filled, "page-1", "pdf", &options).unwrap();
    let engine = engine.borrow();
    let mut sources = SvgSources::new(&filled);
    sources.text = Some(&engine);
    sources.template = Some(&stored.pages[0]);
    assert_eq!(svg, write_svg(&scene, &sources).unwrap());

    // Through the thermal profile, the document as stored: the scene at the
    // profile's 203 dpi, the QR code's data the expression itself.
    let thermal = String::from_utf8(export(
        &document,
        &json!({ "format": "svg", "profile": "thermal" }),
    ))
    .unwrap();
    assert!(
        thermal.contains("data-mb-data=\"{{name}}\" data-mb-template=\"{{name}}\""),
        "{thermal}"
    );
    assert_ne!(thermal, svg);

    for refused in [
        json!({ "format": "svg", "profile": "pdf", "records": { "indices": [0, 1] } }),
        json!({ "format": "svg", "profile": "pdf", "copies": 2 }),
        json!({ "format": "svg", "profile": "pdf", "pages": ["page-1", "page-1"] }),
        json!({ "format": "svg", "profile": "pdf", "pages": ["absent"] }),
        json!({ "format": "svg", "profile": "pdf", "dpi": 300 }),
        json!({ "format": "svg", "profile": "pdf", "firstSlot": 1 }),
        json!({ "format": "svg", "profile": "absent" }),
    ] {
        let error = mb_studio_wasm::export_document(&document, &refused.to_string()).unwrap_err();
        assert_eq!(error.code().as_str(), "request.invalid_json", "{refused}");
    }

    let mut broken = template_document();
    broken["pages"][0]["elements"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "ean", "type": "barcode", "symbology": "ean13", "data": "123",
            "transform": { "x": 1000, "y": 1000, "width": 20000, "height": 8000 }
        }));
    let error = mb_studio_wasm::export_document(
        &serde_json::to_vec(&broken).unwrap(),
        &json!({ "format": "svg", "profile": "pdf" }).to_string(),
    )
    .unwrap_err();
    assert_eq!(error.code().as_str(), "render.barcode");
    assert_eq!(
        error.details().field.as_deref(),
        Some("/pages/0/elements/4")
    );
}
