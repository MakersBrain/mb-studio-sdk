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
//! dpi: 266 records, single and batch, the plan's length and SHA-256 or its
//! error text. The records of `images` and `image-crop-small` are left out:
//! their goldens print another raster on v6 on purpose (question 4 of
//! mb-studio's E1 stories; their thermal records hold a `v6` raster).
use mb_printer_core::{capabilities, limits::PlanLimits, page, raster::PackedMonoRaster};
use mb_studio_render::store::sha256_hex;
use mb_studio_render::v5::limits::WireLimits;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const RECORDS: &str = "fixtures/thermal-plan/records.json";
const CORPUS: &str = "tools/convert-v5/fixtures/expected";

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
/// profile's dpi, as the printer module reads a `MonoPage`.
fn golden_page(name: &str) -> page::Page {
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
    page::Page {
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
    }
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
        let documents: Vec<&str> = record["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        let Some(names) = documents
            .iter()
            .map(|id| id.strip_prefix("v5/"))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        // The goldens that print another raster on v6 on purpose.
        if names.iter().any(|name| {
            json_file(&format!("{CORPUS}/{name}.thermal.json"))
                .get("v6")
                .is_some()
        }) {
            continue;
        }
        let pages: Vec<page::Page> = names.iter().map(|name| golden_page(name)).collect();
        let mut options: Value = serde_json::from_str(record["options"].as_str().unwrap()).unwrap();
        if record["call"] == "batch" {
            options["batch"] = true.into();
        }
        let plan = outcome(plan_pages(
            record["model"].as_str().unwrap(),
            &pages,
            &options.to_string(),
        ));
        if plan != record["plan"] {
            problems.push(format!(
                "{}: {plan}, recorded {}",
                record["name"], record["plan"]
            ));
        }
        replayed += 1;
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(replayed, 266, "the records of the v5 corpus but images");
}
