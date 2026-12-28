// SPDX-License-Identifier: AGPL-3.0-or-later
//! The E2-02 plan records' cases and their planning step, shared by the two
//! tests that replay them: `tests/thermal_plan.rs`, which draws each
//! document's page with v5, and `tests/thermal_identity.rs` (story E4-16),
//! which draws the converted goldens' pages through the current print path.
//! Both run the same case list and plan the pages the same way, so a record
//! means the same in both.
//!
//! A case names its documents by id: `v5/<corpus name>`, `golden/<render
//! golden name>`, `thermal-plan/<label>` or `derived/<name>`. Planning takes
//! the printer module's path: each document's page, then
//! `mb_printer_core::page::plan_pages` with the limits and error texts of the
//! printer module's `plan_json`; the head raster is the page after
//! `page::fit_to_head`: the Brother media fit, the rotation and the head
//! placement. A test says how it draws a page by implementing [`Draw`].
//!
//! Include it with `#[path = "support/thermal_plan.rs"] mod plan;`. It needs
//! mb-printer-core, which the crate archive leaves out, so the archive leaves
//! out this folder and the tests that include it (`Cargo.toml`, `exclude`).
#![allow(dead_code)]

use mb_printer_core::{capabilities, limits::PlanLimits, page};
use mb_studio_render::v5::limits::WireLimits;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The records, from the workspace root.
pub const RECORDS: &str = "fixtures/thermal-plan/records.json";

/// One model for each protocol of `crates/mb-printer-core/data/printers.json`,
/// with the 300 dpi M02 Pro and both Brother models.
pub const MODELS: [&str; 9] = [
    "p12",
    "m02-pro",
    "m03",
    "m04s-53",
    "m110",
    "pm241",
    "d-series",
    "ql-1100",
    "ql-1110nwb",
];
pub const BROTHER: [&str; 2] = ["ql-1100", "ql-1110nwb"];
pub const CUT_MODES: [&str; 3] = ["after-each", "after-job", "none"];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ids of the documents the cases print, but the derived ones, in the
/// order the defaults cases take them: the v5 corpus in byte order of the
/// names (`corpus`), the render goldens of `fixtures/wasm/render-goldens.json`
/// in file order, then the two labels of `fixtures/thermal-plan`.
pub fn source_ids(corpus: &[String]) -> Vec<String> {
    let mut ids: Vec<String> = corpus.iter().map(|name| format!("v5/{name}")).collect();
    let path = workspace().join("fixtures/wasm/render-goldens.json");
    let goldens: Value = serde_json::from_slice(
        &fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display())),
    )
    .unwrap();
    for case in goldens["cases"].as_array().unwrap() {
        ids.push(format!("golden/{}", case["name"].as_str().unwrap()));
    }
    for name in ["tape-12mm", "dk-near-62x29"] {
        ids.push(format!("thermal-plan/{name}"));
    }
    ids
}

#[derive(Clone, Copy)]
pub struct Continuous {
    pub cut_mode: &'static str,
    pub extra_feed_before_um: i64,
    pub extra_feed_after_um: i64,
    pub chain_copies: bool,
}

/// The options text the editor sends (`printer-sdk-adapter.ts`, `plan` and
/// `planBatch`), with its keys in the same order.
pub fn options(
    copies: u64,
    density: Option<u8>,
    streaming: bool,
    lzo: bool,
    continuous: Option<Continuous>,
) -> String {
    let mut text = format!("{{\"copies\":{copies}");
    if let Some(density) = density {
        text += &format!(",\"density\":{density}");
    }
    text += &format!(",\"streaming\":{streaming},\"lzo\":{lzo}");
    if let Some(job) = continuous {
        text += &format!(
            ",\"continuous\":{{\"cutMode\":\"{}\",\"extraFeedBeforeUm\":{},\"extraFeedAfterUm\":{},\"chainCopies\":{}}}",
            job.cut_mode, job.extra_feed_before_um, job.extra_feed_after_um, job.chain_copies
        );
    }
    text + "}"
}

pub fn editor_defaults() -> String {
    options(1, None, false, false, None)
}

pub fn continuous_options(copies: u64, cut_mode: &'static str, chain_copies: bool) -> String {
    options(
        copies,
        None,
        false,
        false,
        Some(Continuous {
            cut_mode,
            extra_feed_before_um: 0,
            extra_feed_after_um: 0,
            chain_copies,
        }),
    )
}

/// One record's inputs: its name, documents, model, call (`batch` for the
/// batch call) and options text.
#[derive(Clone)]
pub struct Case {
    pub name: String,
    pub documents: Vec<String>,
    pub model: &'static str,
    pub batch: bool,
    pub options: String,
}

fn case(
    variant: &str,
    documents: &[&str],
    model: &'static str,
    batch: bool,
    options: String,
) -> Case {
    Case {
        name: format!("{variant} {} {model}", documents.join("+")),
        documents: documents.iter().map(|id| (*id).to_owned()).collect(),
        model,
        batch,
        options,
    }
}

/// Every case, in the order of the records; `ids` are the documents of the
/// defaults cases ([`source_ids`]), the other cases name theirs.
pub fn cases(ids: &[String]) -> Vec<Case> {
    let mut cases = Vec::new();
    // What the editor sends by default on the Bluetooth route: one copy, the
    // printer's density, and no streaming, which the editor turns on for
    // every other transport (`streaming = kind !== 'bluetooth'`).
    for id in ids.iter().filter(|id| !id.starts_with("derived/")) {
        for model in MODELS {
            cases.push(case("defaults", &[id], model, false, editor_defaults()));
        }
    }
    // Three copies with a density, on every model.
    for document in [
        "v5/example-label",
        "v5/media-rectangle",
        "v5/media-continuous-fit",
        "golden/text",
        "thermal-plan/tape-12mm",
    ] {
        for model in MODELS {
            cases.push(case(
                "copies-3-density-8",
                &[document],
                model,
                false,
                options(3, Some(8), false, false, None),
            ));
        }
    }
    // Streaming, as the editor sends it on USB, serial and the network: it
    // drops the per-chunk delay, which is 0 on Brother anyway, so the
    // other protocols show it. One LZO record, refused today, on the M110.
    for model in MODELS
        .into_iter()
        .filter(|model| *model != "d-series" && !BROTHER.contains(model))
    {
        cases.push(case(
            "streaming",
            &["thermal-plan/tape-12mm"],
            model,
            false,
            options(1, None, true, false, None),
        ));
    }
    cases.push(case(
        "lzo",
        &["thermal-plan/tape-12mm"],
        "m110",
        false,
        options(1, None, false, true, None),
    ));
    // The transport switches on Brother.
    for document in [
        "v5/example-label",
        "v5/template",
        "v5/media-continuous-fixed",
    ] {
        for model in BROTHER {
            for (variant, streaming, lzo) in [
                ("streaming", true, false),
                ("lzo", false, true),
                ("streaming-lzo", true, true),
            ] {
                cases.push(case(
                    variant,
                    &[document],
                    model,
                    false,
                    options(1, None, streaming, lzo, None),
                ));
            }
        }
    }
    // Each continuous cut mode, with copies cut apart or chained, and with
    // an extra feed.
    for document in ["v5/media-continuous-fit", "v5/media-continuous-fixed"] {
        for model in BROTHER {
            for cut_mode in CUT_MODES {
                for (suffix, copies, chain_copies, before, after) in [
                    ("", 2, false, 0, 0),
                    ("-chained", 2, true, 0, 0),
                    ("-extra-feed", 1, false, 2_000, 3_000),
                ] {
                    cases.push(case(
                        &format!("{cut_mode}{suffix}"),
                        &[document],
                        model,
                        false,
                        options(
                            copies,
                            None,
                            false,
                            false,
                            Some(Continuous {
                                cut_mode,
                                extra_feed_before_um: before,
                                extra_feed_after_um: after,
                                chain_copies,
                            }),
                        ),
                    ));
                }
            }
        }
        cases.push(case(
            "after-each",
            &[document],
            "m03",
            false,
            continuous_options(2, "after-each", false),
        ));
    }
    cases.push(case(
        "after-each",
        &["v5/example-label"],
        "ql-1100",
        false,
        continuous_options(2, "after-each", false),
    ));
    // The Brother batch, which the editor also calls with a single document.
    for model in BROTHER {
        for documents in [
            &["v5/example-label"][..],
            &["v5/example-label", "v5/atelier-products"][..],
            &["thermal-plan/dk-near-62x29"][..],
        ] {
            cases.push(case(
                "batch-copies-2",
                documents,
                model,
                true,
                options(2, None, false, false, None),
            ));
        }
        // media-continuous-fit is 23 mm long, under the Brother minimum of
        // 25.4 mm, so the continuous batches use media-continuous-fixed, as
        // one label and as two, and one batch records the short label's
        // error.
        cases.push(case(
            "batch-copies-2-after-each",
            &["v5/media-continuous-fit"],
            model,
            true,
            continuous_options(2, "after-each", false),
        ));
        for documents in [
            &["v5/media-continuous-fixed"][..],
            &["v5/media-continuous-fixed", "v5/media-continuous-fixed"][..],
        ] {
            cases.push(case(
                "batch-copies-2",
                documents,
                model,
                true,
                options(2, None, false, false, None),
            ));
            for cut_mode in CUT_MODES {
                for (suffix, chain) in [("", false), ("-chained", true)] {
                    cases.push(case(
                        &format!("batch-copies-2-{cut_mode}{suffix}"),
                        documents,
                        model,
                        true,
                        continuous_options(2, cut_mode, chain),
                    ));
                }
            }
        }
    }
    // The per-document checks of the batch call: one roll width, DPI and
    // media mode for the whole job (the width case is below).
    for documents in [
        &["v5/example-label", "derived/example-label-300dpi"][..],
        &[
            "v5/media-continuous-fixed",
            "derived/media-continuous-fixed-die-cut",
        ][..],
    ] {
        cases.push(case(
            "batch-copies-2",
            documents,
            "ql-1100",
            true,
            options(2, None, false, false, None),
        ));
    }
    // The per-document Brother media fit: die-cut labels of two heights,
    // continuous labels of mixed lengths on one roll, a continuous width no
    // DK roll has, a die-cut label no DK label matches, a label the DK fit
    // scales up, and a label wider than the head.
    for model in BROTHER {
        cases.push(case(
            "batch-copies-2",
            &["thermal-plan/dk-near-62x29", "derived/dk-near-62x29-100mm"],
            model,
            true,
            options(2, None, false, false, None),
        ));
        cases.push(case(
            "defaults",
            &["derived/dk-near-62x29-203dpi"],
            model,
            false,
            editor_defaults(),
        ));
    }
    for documents in [
        &[
            "v5/media-continuous-fixed",
            "derived/media-continuous-fixed-60mm",
        ][..],
        &[
            "derived/media-continuous-fixed-45mm-wide",
            "derived/media-continuous-fixed-45mm-wide",
        ][..],
    ] {
        for model in BROTHER {
            cases.push(case(
                "batch-copies-2-after-each",
                documents,
                model,
                true,
                continuous_options(2, "after-each", false),
            ));
        }
    }
    for document in [
        "derived/media-continuous-fixed-60mm",
        "derived/media-continuous-fixed-45mm-wide",
        "derived/text-120mm-300dpi",
    ] {
        cases.push(case(
            "defaults",
            &[document],
            "ql-1100",
            false,
            editor_defaults(),
        ));
    }
    for documents in [
        &["v5/text", "v5/text"][..],
        &["derived/text-120mm-300dpi"][..],
    ] {
        cases.push(case(
            "batch-copies-2",
            documents,
            "ql-1100",
            true,
            options(2, None, false, false, None),
        ));
    }
    let pair = ["v5/example-label", "v5/atelier-products"];
    cases.push(case(
        "batch-copies-2",
        &pair,
        "m03",
        true,
        options(2, None, false, false, None),
    ));
    cases.push(case(
        "batch-copies-2",
        &["v5/example-label", "v5/colours"],
        "ql-1100",
        true,
        options(2, None, false, false, None),
    ));
    cases.push(case(
        "batch-copies-200",
        &pair,
        "ql-1100",
        true,
        options(200, None, false, false, None),
    ));
    cases
}

pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn printer(model: &str) -> capabilities::PrinterDefinition {
    capabilities::by_id(model).unwrap_or_else(|| panic!("unknown model {model}"))
}

/// The largest plan JSON the printer module returns (`PLAN_OUTPUT_BYTES` in
/// `mb-printer-wasm`), the document output cap.
pub const PLAN_OUTPUT_BYTES: usize = 128 * 1024 * 1024;

/// The printer-side limits of the printer module's exports: the defaults,
/// with the plan's owned bytes capped at a quarter of the output cap, since
/// JSON can write each byte as four.
pub fn plan_limits() -> PlanLimits {
    let mut limits = PlanLimits::default();
    limits.max_plan_bytes = limits.max_plan_bytes.min(PLAN_OUTPUT_BYTES / 4);
    limits
}

/// The text of a page error, as the printer module gives it: the head
/// fitting's as the renderer gave it before the split, the others as they
/// are.
pub fn print_path_error(error: page::PageError) -> String {
    match error {
        page::PageError::InvalidPage | page::PageError::TooLarge => "canvas is too large".into(),
        page::PageError::MediaDependentHeadWidth => {
            format!("unsupported resource element: {error}")
        }
        error => error.to_string(),
    }
}

/// The printer module's `plan_json`: the encoded input limit of the options,
/// the model, the options, then `page::plan_pages`, as plan JSON within the
/// output cap.
pub fn plan_pages(model: &str, pages: &[page::Page], options: &str) -> Result<String, String> {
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

/// A result as the records keep it: the value, or the error text in its
/// place.
#[derive(Clone, Serialize)]
#[serde(untagged)]
pub enum Outcome<T> {
    Done(T),
    Failed { error: String },
}

impl<T> Outcome<T> {
    pub fn failed(error: impl ToString) -> Self {
        Self::Failed {
            error: error.to_string(),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Head {
    pub width_bytes: u16,
    pub height: u32,
    pub sha256: String,
}

#[derive(Clone, Serialize)]
pub struct PlanText {
    pub length: usize,
    pub sha256: String,
}

/// A record as `fixtures/thermal-plan/records.json` holds it.
#[derive(Clone, Serialize)]
pub struct Record {
    pub name: String,
    pub call: &'static str,
    pub documents: Vec<String>,
    pub model: &'static str,
    pub options: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<Outcome<Head>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heads: Option<Vec<Outcome<Head>>>,
    pub plan: Outcome<PlanText>,
}

/// The raster a document's plan is made from: its page fitted to the head of
/// `model`, or the error of drawing or fitting it.
pub fn head(page: Result<page::Page, String>, model: &str) -> Outcome<Head> {
    let fitted = page.and_then(|page| {
        page::fit_to_head(
            &page.raster.unpack(),
            &printer(model),
            &page.media,
            &plan_limits(),
        )
        .map_err(print_path_error)
    });
    match fitted {
        Ok(raster) => Outcome::Done(Head {
            width_bytes: raster.width_bytes,
            height: raster.height,
            sha256: sha256(&raster.data),
        }),
        Err(error) => Outcome::failed(error),
    }
}

pub fn plan(result: Result<String, String>) -> Outcome<PlanText> {
    match result {
        Ok(text) => Outcome::Done(PlanText {
            length: text.len(),
            sha256: sha256(text.as_bytes()),
        }),
        Err(error) => Outcome::failed(error),
    }
}

/// How a test draws the documents of the cases.
pub trait Draw {
    /// The page of the document `id` that the plan is made from, or the
    /// error text in its place.
    fn page(&mut self, id: &str) -> Result<page::Page, String>;

    /// The page of the document `id` that its head raster is fitted from:
    /// the plan's page unless the test says otherwise.
    fn head_page(&mut self, id: &str) -> Result<page::Page, String> {
        self.page(id)
    }
}

/// The cases replayed with the pages of `draw`; each head raster is fitted
/// once per document and model.
pub struct Replay<D> {
    pub draw: D,
    heads: BTreeMap<(String, &'static str), Outcome<Head>>,
}

impl<D: Draw> Replay<D> {
    pub fn new(draw: D) -> Self {
        Self {
            draw,
            heads: BTreeMap::new(),
        }
    }

    fn head(&mut self, id: &str, model: &'static str) -> Outcome<Head> {
        if let Some(head) = self.heads.get(&(id.to_owned(), model)) {
            return head.clone();
        }
        let head = head(self.draw.head_page(id), model);
        self.heads.insert((id.to_owned(), model), head.clone());
        head
    }

    /// The case printed in two steps: each document drawn to its page, then
    /// the pages planned with the case's options, `"batch": true` added for
    /// the batch call.
    fn print(&mut self, case: &Case) -> Result<String, String> {
        let pages = case
            .documents
            .iter()
            .map(|id| self.draw.page(id))
            .collect::<Result<Vec<_>, _>>()?;
        let mut options: Value = serde_json::from_str(&case.options).unwrap();
        if case.batch {
            options["batch"] = true.into();
        }
        plan_pages(case.model, &pages, &options.to_string())
    }

    /// The record of `case`: its inputs, the head raster of each document
    /// (`head` for the single call, `heads` for the batch call) and the plan.
    pub fn record(&mut self, case: &Case) -> Record {
        let mut heads: Vec<Outcome<Head>> = case
            .documents
            .iter()
            .map(|id| self.head(id, case.model))
            .collect();
        Record {
            name: case.name.clone(),
            call: if case.batch { "batch" } else { "single" },
            documents: case.documents.clone(),
            model: case.model,
            options: case.options.clone(),
            head: (!case.batch).then(|| heads.remove(0)),
            heads: case.batch.then_some(heads),
            plan: plan(self.print(case)),
        }
    }
}

pub fn pretty(value: &impl Serialize) -> String {
    serde_json::to_string_pretty(value).unwrap() + "\n"
}
