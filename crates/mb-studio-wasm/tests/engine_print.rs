// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-05's second criterion: the E2-02 plan records, replayed from the
//! converted goldens through `Engine.planPrint`, give the same plan bytes.
//!
//! `Engine.planPrint` renders each page of the job in the engine worker and
//! plans the pages there with the printer module (E2-45a). On v6 the worker
//! renders a page with `renderMonoPageV6`, which this crate exports, and
//! plans the pages with the printer module's `plan`, as it plans the pages
//! of `renderMonoPage` today; mb-studio's worker composes the two. This test
//! takes the same path natively: `render_mono_page_v6` of each page, then
//! `mb_printer_core::page::plan_pages` through the core dev-dependency, with
//! the limits and error texts of the printer module's `plan_json`, as
//! mb-studio-render's `tests/thermal_plan.rs` does for the v5 pages.
//!
//! Every record of `fixtures/thermal-plan/records.json` whose documents are
//! all of the v5 corpus (`v5/<name>`, the `thermal-input` documents) is
//! replayed from the converted golden of each (`tools/convert-v5/fixtures/
//! expected/<name>.mbs.json`), through its thermal profile at the profile's
//! dpi: 208 records, single and batch, the plan's length and SHA-256 or its
//! error text. The 76 records of the five goldens that print another raster
//! on v6 on purpose are apart: `images` and `image-crop-small` (question 4
//! of mb-studio's E1 stories), and `colours`, `elements` and
//! `media-continuous-fit`, whose line the SDK drew along its box's diagonal
//! (story E3-52). They print the `v6` raster of their thermal records, which
//! `renderMonoPageV6` draws, and `fixtures/engine-print.json` records what
//! those rasters plan into; the records whose error does not depend on the
//! raster give the recorded error. Run with `UPDATE_ENGINE_PRINT=1` to
//! rewrite that file after a change meant to change those plans.
use mb_printer_core::{capabilities, limits::PlanLimits, page, raster::PackedMonoRaster};
use mb_studio_render::store::sha256_hex;
use mb_studio_render::v5::limits::WireLimits;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const RECORDS: &str = "fixtures/thermal-plan/records.json";
const CORPUS: &str = "tools/convert-v5/fixtures/expected";
const V6_PLANS: &str = "fixtures/engine-print.json";
const UPDATE: &str = "UPDATE_ENGINE_PRINT";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn json_file(path: &str) -> Value {
    serde_json::from_slice(&fs::read(workspace().join(path)).unwrap()).unwrap()
}

/// The largest plan JSON the printer module returns (`PLAN_OUTPUT_BYTES` in
/// `mb-printer-wasm`).
const PLAN_OUTPUT_BYTES: usize = 128 * 1024 * 1024;

/// The printer module's limits: the defaults, the plan's owned bytes capped
/// at a quarter of the output cap.
fn plan_limits() -> PlanLimits {
    let mut limits = PlanLimits::default();
    limits.max_plan_bytes = limits.max_plan_bytes.min(PLAN_OUTPUT_BYTES / 4);
    limits
}

/// The text of a page error, as the printer module gives it.
fn print_path_error(error: page::PageError) -> String {
    match error {
        page::PageError::InvalidPage | page::PageError::TooLarge => "canvas is too large".into(),
        page::PageError::MediaDependentHeadWidth => {
            format!("unsupported resource element: {error}")
        }
        error => error.to_string(),
    }
}

/// The printer module's `plan_json` of the pages.
fn plan_pages(model: &str, pages: &[page::Page], options: &str) -> Result<String, String> {
    if options.len() > WireLimits::default().max_input_bytes {
        return Err("request exceeds encoded input limit".into());
    }
    let printer = capabilities::by_id(model).ok_or_else(|| format!("unknown model: {model}"))?;
    let job = page::JobOptions::from_json(options).map_err(|error| error.to_string())?;
    let plan = page::plan_pages(&printer, pages, &job, &plan_limits()).map_err(print_path_error)?;
    let text = serde_json::to_string(&plan).map_err(|error| error.to_string())?;
    if text.len() > PLAN_OUTPUT_BYTES {
        return Err("encoded output exceeds processing limit".into());
    }
    Ok(text)
}

/// The page of a converted golden, through its thermal profile at the
/// profile's dpi, as the printer module reads a `MonoPage`, and the SHA-256
/// of its dots, packed as the thermal records pack a raster.
fn golden_page(name: &str) -> (page::Page, String) {
    let path = format!("{CORPUS}/{name}.mbs.json");
    let bytes = fs::read(workspace().join(&path)).unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    let profile = &document["outputs"][0];
    assert_eq!(profile["kind"], "thermal", "{name}");
    let options = json!({ "dpi": profile["dpi"], "profile": profile["id"] });
    let mono = mb_studio_wasm::render_mono_page_v6(
        &bytes,
        document["pages"][0]["id"].as_str().unwrap(),
        &options.to_string(),
    )
    .unwrap_or_else(|error| panic!("{name}: {}", error.text()));
    let sha256 = sha256_hex(mono.raster.bytes());
    let page = page::Page {
        raster: PackedMonoRaster::try_new(
            mono.raster.width(),
            mono.raster.height(),
            mono.raster.bytes().to_vec(),
            u64::MAX,
        )
        .unwrap(),
        dpi: mono.dpi,
        media: page::MediaSpec {
            width_um: mono.media.width_um,
            height_um: mono.media.height_um,
            continuous: mono.media.continuous,
        },
    };
    (page, sha256)
}

/// The names of the v5 corpus documents of a record, or `None` for a record
/// of another corpus.
fn corpus_names(record: &Value) -> Option<Vec<String>> {
    record["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().strip_prefix("v5/").map(str::to_owned))
        .collect()
}

/// Whether a golden prints its thermal record's `v6` raster (E1 question 4).
fn prints_v6_raster(name: &str) -> bool {
    json_file(&format!("{CORPUS}/{name}.thermal.json"))
        .get("v6")
        .is_some()
}

/// The plan of a record, from the pages of its goldens.
fn replay(record: &Value, names: &[String]) -> Value {
    let pages: Vec<page::Page> = names.iter().map(|name| golden_page(name).0).collect();
    let mut options: Value = serde_json::from_str(record["options"].as_str().unwrap()).unwrap();
    if record["call"] == "batch" {
        options["batch"] = true.into();
    }
    outcome(plan_pages(
        record["model"].as_str().unwrap(),
        &pages,
        &options.to_string(),
    ))
}

/// A plan as the records keep it: its length and SHA-256, or the error text.
fn outcome(result: Result<String, String>) -> Value {
    match result {
        Ok(text) => json!({ "length": text.len(), "sha256": sha256_hex(text.as_bytes()) }),
        Err(error) => json!({ "error": error }),
    }
}

#[test]
fn the_plan_records_replayed_from_the_converted_goldens_give_the_same_plans() {
    let records = json_file(RECORDS);
    let mut replayed = 0;
    let mut problems = Vec::new();
    for record in records["records"].as_array().unwrap() {
        let Some(names) = corpus_names(record) else {
            continue;
        };
        // The goldens that print another raster on v6 on purpose.
        if names.iter().any(|name| prints_v6_raster(name)) {
            continue;
        }
        let plan = replay(record, &names);
        if plan != record["plan"] {
            problems.push(format!(
                "{}: {plan}, recorded {}",
                record["name"], record["plan"]
            ));
        }
        replayed += 1;
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(
        replayed, 208,
        "the records of the v5 corpus but those of the v6 rasters"
    );
}

/// The goldens whose thermal record has a `v6` raster: crops read in
/// permille (E1 question 4) and lines whose box has a height (story E3-52).
const V6_RASTERS: [&str; 5] = [
    "colours",
    "elements",
    "image-crop-small",
    "images",
    "media-continuous-fit",
];

/// The 76 records of the goldens whose thermal record has a `v6` raster
/// ([`V6_RASTERS`]): `renderMonoPageV6` draws that raster, its plans are
/// those `fixtures/engine-print.json` records, and the records whose error
/// does not depend on the raster give the error that
/// `fixtures/thermal-plan/records.json` records.
#[test]
fn the_plan_records_of_the_v6_rasters_give_the_recorded_plans() {
    let goldens = fs::read_dir(workspace().join(CORPUS)).unwrap();
    for name in goldens.filter_map(|entry| {
        let name = entry.unwrap().file_name().into_string().unwrap();
        name.strip_suffix(".mbs.json").map(str::to_owned)
    }) {
        assert_eq!(
            prints_v6_raster(&name),
            V6_RASTERS.contains(&name.as_str()),
            "{name}"
        );
    }
    for name in V6_RASTERS {
        let raster = &json_file(&format!("{CORPUS}/{name}.thermal.json"))["v6"];
        let (page, sha256) = golden_page(name);
        assert_eq!(
            json!([page.raster.width(), page.raster.height(), sha256]),
            json!([raster["width"], raster["height"], raster["sha256"]]),
            "{name}: renderMonoPageV6 does not draw the v6 raster"
        );
    }
    let records = json_file(RECORDS);
    let mut plans = Vec::new();
    for record in records["records"].as_array().unwrap() {
        let Some(names) = corpus_names(record) else {
            continue;
        };
        if !names.iter().any(|name| prints_v6_raster(name)) {
            continue;
        }
        let plan = replay(record, &names);
        if record["plan"]["error"]
            .as_str()
            .is_some_and(|error| error.starts_with("unsupported resource element"))
        {
            assert_eq!(plan, record["plan"], "{}", record["name"]);
        }
        plans.push(json!({ "name": record["name"], "plan": plan }));
    }
    assert_eq!(plans.len(), 76);
    let fixture = json!({
        "spdxLicense": "AGPL-3.0-or-later",
        "description": "The plans of the records of fixtures/thermal-plan/records.json whose goldens print the v6 raster of their thermal records on purpose (images and image-crop-small, E1 question 4; colours, elements and media-continuous-fit, story E3-52), story E3-05: each page drawn by renderMonoPageV6 from the converted golden and planned by the printer module, the plan's length and SHA-256 or its error text. Written by crates/mb-studio-wasm/tests/engine_print.rs; run it with UPDATE_ENGINE_PRINT=1 to rewrite; wasm-node-equivalence.cjs holds the module and the printer module to it.",
        "records": plans,
    });
    let path = workspace().join(V6_PLANS);
    let text = format!("{}\n", serde_json::to_string_pretty(&fixture).unwrap());
    if std::env::var_os(UPDATE).is_some() {
        fs::write(&path, text).unwrap();
    } else {
        assert!(
            fs::read_to_string(&path).is_ok_and(|recorded| recorded == text),
            "{V6_PLANS} differs from the plans; run with {UPDATE}=1 after a change meant to change them"
        );
    }
}
