// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the editor prints today, from the document to the protocol plan
//! bytes (story E2-02), recorded before any printing code moved, and checked
//! here end to end across the split (story E2-12).
//!
//! After the split the editor prints in two steps: the Studio module renders
//! each document to a page (`renderMonoPage`), and the printer module plans
//! the pages (`plan`). This test takes the same path natively: it renders
//! each document with this crate's v5 renderer and packs it, as the Studio
//! module's `render_mono_page` does, then plans the pages with
//! `mb_printer_core::page::plan_pages` through the core dev-dependency, with
//! the limits and error texts of the printer module's `plan_json`. The head
//! raster is the page after `page::fit_to_head`: the Brother media fit, the
//! rotation and the head placement.
//!
//! `fixtures/thermal-plan/records.json` holds one record per case: its inputs
//! by name (the documents, the model, the options text the editor would
//! send), then the head raster of each document (`widthBytes`, `height` and
//! the SHA-256 of the packed bytes) and the plan (the length and SHA-256 of
//! the JSON text the export returns), each replaced by the error text when
//! today's code refuses it. The documents are the v5 corpus as the editor
//! sends it to print (`tools/convert-v5/fixtures/v5/*.thermal-input.json`,
//! story E1-11), the six documents of `fixtures/wasm/render-goldens.json`
//! and the two labels of `fixtures/thermal-plan`: `tape-12mm.json`, which
//! fits the P12's 12 mm tape as none of the others does, and
//! `dk-near-62x29.json`, 61.5 x 29.5 mm, which the single-label call plans
//! as a 62 x 29 mm DK label and the batch call as 62 x 30 mm. Seven
//! `derived/` documents, each one of those with one media value changed by
//! the test and written to `fixtures/thermal-plan/derived/`, cover the
//! per-document checks of the batch call and of the Brother media fit (see
//! `derived`).
//!
//! The records were made with the printer module's one-call exports,
//! `renderProtocolPlanWithOptions` and `renderProtocolBatchPlanWithOptions`;
//! story E2-09 proved that the two steps give every record the same plan
//! text or error text. The printer side keeps its own records of page to
//! plan, `fixtures/protocol/page-plans.json`, which
//! `crates/mb-printer-wasm/tests/thermal_plan_records.rs` writes from the
//! pages alone.
//!
//! Run with `UPDATE_THERMAL_PLANS=1` to rewrite the files after a change
//! that is meant to change what prints; without it the test compares and
//! names every case that differs.
//!
//! The cases and the planning step are in `tests/support/thermal_plan.rs`,
//! which `tests/thermal_identity.rs` (story E4-16) shares to replay the
//! records of the converted goldens through the current print path; the v5
//! documents are read through `tests/support/corpus.rs`.
#[path = "support/corpus.rs"]
mod corpus;
#[path = "support/thermal_plan.rs"]
mod plan;

use mb_printer_core::{page, raster::PackedMonoRaster};
use mb_studio_render::v5::{
    Document,
    limits::{ProcessingLimits, WireLimits},
    render,
};
use plan::{BROTHER, CUT_MODES, MODELS, Record, Replay, pretty, print_path_error, printer};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const UPDATE: &str = "UPDATE_THERMAL_PLANS";
const DERIVED: &str = "fixtures/thermal-plan/derived";

fn workspace() -> PathBuf {
    corpus::workspace()
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

struct Source {
    /// `v5/<corpus name>` or `golden/<render golden name>`.
    id: String,
    text: String,
}

/// The v5 corpus as the editor prints it, in byte order of the names, the
/// render goldens in file order, then the two labels of
/// `fixtures/thermal-plan`.
fn sources() -> Vec<Source> {
    let folder = corpus::v5_inputs();
    let mut names: Vec<String> = fs::read_dir(&folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".thermal-input.json").map(str::to_owned))
        .collect();
    names.sort();
    assert_eq!(names.len(), 18, "the v5 corpus has 18 print documents");
    let mut sources: Vec<Source> = names
        .iter()
        .map(|name| Source {
            text: read(&folder.join(format!("{name}.thermal-input.json"))),
            id: format!("v5/{name}"),
        })
        .collect();
    let goldens: Value = serde_json::from_str(&read(
        &workspace().join("fixtures/wasm/render-goldens.json"),
    ))
    .unwrap();
    for case in goldens["cases"].as_array().unwrap() {
        sources.push(Source {
            id: format!("golden/{}", case["name"].as_str().unwrap()),
            text: serde_json::to_string(&case["document"]).unwrap(),
        });
    }
    // No document of either set fits the 12 mm head of the P12 tape printer,
    // and none is close enough to 62 x 29 mm for the single-label Brother
    // call to infer that DK label, which the batch call does not. One label
    // of each kind is added.
    for name in ["tape-12mm", "dk-near-62x29"] {
        sources.push(Source {
            id: format!("thermal-plan/{name}"),
            text: read(&workspace().join(format!("fixtures/thermal-plan/{name}.json"))),
        });
    }
    assert_eq!(sources.len(), 26);
    let ids: Vec<&str> = sources.iter().map(|source| source.id.as_str()).collect();
    assert_eq!(ids, plan::source_ids(&names), "the documents of the cases");
    sources.extend(derived(&sources));
    sources
}

/// Documents with one media value changed, for the per-document checks of
/// the batch call and the Brother media fit, which a page-based plan with one
/// media for the whole job must keep: a second DPI and a die-cut copy of a
/// continuous label beside the same width (the batch refuses both), a longer
/// continuous label of the same roll width (a batch of mixed lengths), a
/// continuous width no DK roll has (no media fit), a label wider than the
/// Brother head, a 100 mm high copy of the near-62 x 29 label (a die-cut
/// batch of two heights, each matched to its own DK label) and a 203 dpi copy
/// of it (the DK fit scales up). The test writes each to
/// `fixtures/thermal-plan/derived/<name>.json`, so that the Node check reads
/// the same documents.
fn derived(sources: &[Source]) -> Vec<Source> {
    let base = |id: &str| -> Value {
        let source = sources.iter().find(|source| source.id == id).unwrap();
        serde_json::from_str(&source.text).unwrap()
    };
    let derive = |name: &str, from: &str, edit: &dyn Fn(&mut Value)| {
        let mut document = base(from);
        edit(&mut document["media"]);
        Source {
            id: format!("derived/{name}"),
            text: pretty(&document),
        }
    };
    vec![
        derive("example-label-300dpi", "v5/example-label", &|media| {
            media["dpi"] = 300.into();
        }),
        derive(
            "media-continuous-fixed-die-cut",
            "v5/media-continuous-fixed",
            &|media| {
                media["continuous"] = false.into();
            },
        ),
        derive(
            "media-continuous-fixed-60mm",
            "v5/media-continuous-fixed",
            &|media| {
                media["height"] = 60_000.into();
                media["printableBounds"]["height"] = 60_000.into();
            },
        ),
        derive(
            "media-continuous-fixed-45mm-wide",
            "v5/media-continuous-fixed",
            &|media| {
                media["width"] = 45_000.into();
                media["printableBounds"]["width"] = 45_000.into();
            },
        ),
        derive("text-120mm-300dpi", "v5/text", &|media| {
            media["width"] = 120_000.into();
            media["printableBounds"]["width"] = 120_000.into();
            media["dpi"] = 300.into();
        }),
        derive(
            "dk-near-62x29-100mm",
            "thermal-plan/dk-near-62x29",
            &|media| {
                media["height"] = 100_000.into();
                media["printableBounds"]["height"] = 100_000.into();
            },
        ),
        derive(
            "dk-near-62x29-203dpi",
            "thermal-plan/dk-near-62x29",
            &|media| {
                media["dpi"] = 203.into();
            },
        ),
    ]
}

/// A document rendered and dithered with its own setting, packed eight dots
/// to a byte, most significant bit first, with its dpi and media: the page
/// the Studio module's `render_mono_page` returns, as the printer side
/// reads it.
fn mono_page(document: &Document) -> Result<page::Page, String> {
    let raster = render::render_with_limits(
        document,
        render::options_for_document(document),
        &ProcessingLimits::default(),
    )
    .map_err(|error| error.to_string())?;
    let raster = raster
        .pack_msb()
        .ok()
        .and_then(|bytes| {
            PackedMonoRaster::try_new(raster.width, raster.height, bytes, u64::MAX).ok()
        })
        .ok_or_else(|| print_path_error(page::PageError::InvalidPage))?;
    Ok(page::Page {
        raster,
        dpi: document.media.dpi,
        media: page::MediaSpec {
            width_um: document.media.width,
            height_um: document.media.height,
            continuous: document.media.continuous,
        },
    })
}

/// The Studio module's `render_mono_page`: the encoded input limit, the
/// JSON, the document's validation, then the page.
fn render_page(text: &str) -> Result<page::Page, String> {
    if text.len() > WireLimits::default().max_input_bytes {
        return Err("request exceeds encoded input limit".into());
    }
    let document = Document::from_json(text).map_err(|error| error.to_string())?;
    document
        .validate_with_limits(&ProcessingLimits::default())
        .map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
    mono_page(&document)
}

/// The v5 documents by id, drawn with this crate's v5 renderer: the plan's
/// page as the Studio module's `render_mono_page` gives it, and the head
/// raster's from the document as it reads, unvalidated.
struct V5Pages<'a> {
    sources: BTreeMap<&'a str, &'a Source>,
}

impl<'a> V5Pages<'a> {
    fn new(sources: &'a [Source]) -> Self {
        Self {
            sources: sources
                .iter()
                .map(|source| (source.id.as_str(), source))
                .collect(),
        }
    }

    fn text(&self, id: &str) -> &'a str {
        &self
            .sources
            .get(id)
            .unwrap_or_else(|| panic!("no document {id}"))
            .text
    }
}

impl plan::Draw for V5Pages<'_> {
    fn page(&mut self, id: &str) -> Result<page::Page, String> {
        render_page(self.text(id))
    }

    fn head_page(&mut self, id: &str) -> Result<page::Page, String> {
        let document = Document::from_json(self.text(id)).map_err(|error| error.to_string())?;
        mono_page(&document)
    }
}

/// A document's media as the coverage checks read it.
#[derive(Clone, Copy)]
struct MediaFacts {
    height_um: i64,
    continuous: bool,
}

struct Recorded {
    records: Vec<Record>,
    /// The derived documents, by file name, and their text.
    derived: Vec<(String, String)>,
    media: BTreeMap<String, MediaFacts>,
}

fn record_all() -> Recorded {
    let sources = sources();
    let ids: Vec<String> = sources.iter().map(|source| source.id.clone()).collect();
    let cases = plan::cases(&ids);
    let mut run = Replay::new(V5Pages::new(&sources));
    let records: Vec<Record> = cases.iter().map(|case| run.record(case)).collect();
    let derived = sources
        .iter()
        .filter_map(|source| {
            let name = source.id.strip_prefix("derived/")?;
            Some((format!("{name}.json"), source.text.clone()))
        })
        .collect();
    let media = sources
        .iter()
        .map(|source| {
            let document = Document::from_json(&source.text).unwrap();
            let facts = MediaFacts {
                height_um: document.media.height,
                continuous: document.media.continuous,
            };
            (source.id.clone(), facts)
        })
        .collect();
    Recorded {
        records,
        derived,
        media,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct File<'a, T> {
    spdx_license: &'static str,
    description: &'static str,
    records: &'a [T],
}

fn records_file(records: &[Record]) -> String {
    pretty(&File {
        spdx_license: "AGPL-3.0-or-later",
        description: "Document to head raster to protocol plan, as the editor prints today (story E2-02). Written by crates/mb-studio-render/tests/thermal_plan.rs; run it with UPDATE_THERMAL_PLANS=1 to rewrite.",
        records,
    })
}

/// Compares the written file with today's output, case by case, so that a
/// change names every case it touches.
fn compare(file: &str, key: &str, text: &str, problems: &mut Vec<String>) {
    let Ok(written) = fs::read_to_string(workspace().join(file)) else {
        problems.push(format!("{file} is missing"));
        return;
    };
    if written == text {
        return;
    }
    let before: Value = serde_json::from_str(&written).unwrap_or(Value::Null);
    let expected: Value = serde_json::from_str(text).unwrap();
    let by_name = |file: &Value| -> BTreeMap<String, Value> {
        file[key]
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| (item["name"].as_str().unwrap_or("").to_owned(), item.clone()))
            .collect()
    };
    let (old, new) = (by_name(&before), by_name(&expected));
    let mut named = false;
    for (name, value) in &new {
        match old.get(name) {
            None => problems.push(format!("{file}: case {name} is new")),
            Some(previous) if previous != value => problems.push(format!(
                "{file}: case {name} differs\n  recorded: {previous}\n  today:    {value}"
            )),
            Some(_) => continue,
        }
        named = true;
    }
    for name in old.keys().filter(|name| !new.contains_key(*name)) {
        problems.push(format!("{file}: case {name} is gone"));
        named = true;
    }
    if !named {
        problems.push(format!(
            "{file} differs from today's output outside the cases (order or layout)"
        ));
    }
}

#[test]
fn plan_records_match_what_the_editor_prints_today() {
    let recorded = record_all();
    let records: Vec<Value> = recorded
        .records
        .iter()
        .map(|record| serde_json::to_value(record).unwrap())
        .collect();
    check_coverage(&records, &recorded.media);
    let files = [(
        "fixtures/thermal-plan/records.json",
        "records",
        records_file(&recorded.records),
    )];
    let derived_folder = workspace().join(DERIVED);
    if std::env::var_os(UPDATE).is_some() {
        for (file, _, text) in &files {
            let path = workspace().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        if derived_folder.is_dir() {
            fs::remove_dir_all(&derived_folder).unwrap();
        }
        fs::create_dir_all(&derived_folder).unwrap();
        for (name, text) in &recorded.derived {
            fs::write(derived_folder.join(name), text).unwrap();
        }
        return;
    }
    let mut problems = Vec::new();
    for (file, key, text) in &files {
        compare(file, key, text, &mut problems);
    }
    // The derived documents, which the Node check reads, must be the ones
    // the records were made from.
    let mut written: Vec<String> = fs::read_dir(&derived_folder)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    written.sort();
    let mut expected: Vec<String> = recorded
        .derived
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    expected.sort();
    if written != expected {
        problems.push(format!(
            "{DERIVED} holds {written:?}, the test derives {expected:?}"
        ));
    }
    for (name, text) in &recorded.derived {
        if fs::read_to_string(derived_folder.join(name))
            .ok()
            .as_deref()
            != Some(text.as_str())
        {
            problems.push(format!(
                "{DERIVED}/{name} differs from the derived document"
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "{}\nRun with {UPDATE}=1 to rewrite the records if the change is intended.",
        problems.join("\n")
    );
}

/// The coverage story E2-02 asks for, checked on every run and before a
/// rewrite, so that a rewrite cannot drop it unnoticed.
fn check_coverage(records: &[Value], media: &BTreeMap<String, MediaFacts>) {
    assert!(records.len() >= 250, "{} records", records.len());
    let mut names: Vec<&str> = records
        .iter()
        .map(|record| record["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    let count = names.len();
    names.dedup();
    assert_eq!(names.len(), count, "record names repeat");
    let facts = |record: &Value| -> Vec<MediaFacts> {
        record["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| media[id.as_str().unwrap()])
            .collect()
    };
    let planned = |record: &&Value| record["plan"].get("sha256").is_some();
    let mut protocols: Vec<String> = records
        .iter()
        .map(|record| {
            let model = record["model"].as_str().unwrap();
            serde_json::to_value(printer(model).protocol)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    protocols.sort();
    protocols.dedup();
    assert_eq!(
        protocols,
        [
            "brother", "d-series", "m-series", "m02", "m04", "m110", "p12", "tspl"
        ]
    );
    // Every protocol with a fixed head width gets a plan; the D-series head
    // width depends on the media, which today's render refuses.
    for model in MODELS {
        let planned_here = records
            .iter()
            .filter(|record| record["model"] == model)
            .filter(planned)
            .count();
        if model == "d-series" {
            assert_eq!(planned_here, 0, "d-series plans today");
        } else {
            assert!(planned_here > 0, "{model} has no plan");
        }
    }
    for cut_mode in CUT_MODES {
        for call in ["single", "batch"] {
            assert!(
                records
                    .iter()
                    .filter(|record| record["call"] == call)
                    .filter(|record| record["options"]
                        .as_str()
                        .unwrap()
                        .contains(&format!("\"cutMode\":\"{cut_mode}\"")))
                    .any(|record| planned(&record)),
                "no {call} plan with cut mode {cut_mode}"
            );
        }
    }
    // Both batch kinds plan, each also with documents of two heights.
    for continuous in [false, true] {
        let kind = if continuous { "continuous" } else { "die-cut" };
        let batches: Vec<Vec<MediaFacts>> = records
            .iter()
            .filter(|record| record["call"] == "batch")
            .filter(planned)
            .map(facts)
            .filter(|documents| documents.iter().all(|media| media.continuous == continuous))
            .collect();
        assert!(!batches.is_empty(), "no batch plan on {kind} media");
        assert!(
            batches.iter().any(|documents| documents
                .iter()
                .any(|media| media.height_um != documents[0].height_um)),
            "no {kind} batch of two heights plans"
        );
    }
    // The batch refuses documents of two roll widths, DPIs or media modes.
    assert!(records.iter().any(|record| record["plan"]["error"]
        == "batch documents must use the same roll width, DPI, and media mode"));
    // Streaming shows on a protocol that paces its chunks.
    assert!(
        records
            .iter()
            .filter(planned)
            .filter(|record| !BROTHER.contains(&record["model"].as_str().unwrap()))
            .any(|record| record["options"]
                .as_str()
                .unwrap()
                .contains("\"streaming\":true")),
        "no streaming plan outside Brother"
    );
    // MakersBrain/mb-printer-sdk#31: the small crop is refused today.
    let crop: Vec<&Value> = records
        .iter()
        .filter(|record| record["documents"][0] == "v5/image-crop-small")
        .collect();
    assert!(!crop.is_empty());
    assert!(
        crop.iter()
            .all(|record| record["plan"].get("error").is_some())
    );
}
