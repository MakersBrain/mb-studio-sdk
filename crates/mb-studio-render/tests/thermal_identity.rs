// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-16: thermal bytes through any print path. Every page of the
//! corpus, and every E2-02 plan record whose documents all have a v6
//! conversion, printed through the current print path and compared with
//! today's records, so that E4 changes thermal output only where
//! `fixtures/rebaseline-e4.json` says.
//!
//! Each page is drawn through one function, [`thermal_page`], which returns
//! the packed mono page the printer module plans, or the error text. Today
//! it is the v6 path, the projection onto v5 and the v5 renderer, as the
//! Studio module's `renderMonoPageV6` draws it ([`projection_page`]); story
//! E4-17 points it at the scene.
//!
//! - **Pages.** The page of each of the 18 converted goldens, through its
//!   thermal profile at the profile's dpi, is held to its thermal record
//!   (`.thermal.json`): the `v6` raster when the record has one, which the
//!   v6 path prints on purpose and whose `reason` says why, the `editor`
//!   raster otherwise. Which goldens have one is read from the records, not
//!   listed here: `images` and `image-crop-small` (E1 question 4), and
//!   `colours`, `elements` and `media-continuous-fit`, whose lines v6 prints
//!   about their middle (E3-52), today.
//! - **Records.** The records of `fixtures/thermal-plan/records.json` whose
//!   documents are all corpus files (`v5/<name>`) are replayed as
//!   `tests/thermal_plan.rs` plays them, from the same case list and through
//!   the same planning step (`tests/support/thermal_plan.rs`): each record's
//!   model, options text and call, with the pages of [`thermal_page`],
//!   fitted to the head and planned with `mb_printer_core::page::plan_pages`
//!   and the printer module's limits and error texts. A record whose
//!   documents all print their `editor` raster is held to its record in
//!   `records.json`, head rasters and plan, or the error text. A record with
//!   a document that prints its `v6` raster is held to
//!   `fixtures/engine-print.json`, the plan or its error text (that file
//!   holds no head raster), and its inputs to `records.json`. The other
//!   records name documents that have no v6 conversion (the render goldens,
//!   the two `thermal-plan` labels and the derived documents);
//!   `tests/thermal_plan.rs` keeps guarding them on v5, and this test names
//!   them as not compared (`v5Only` in `fixtures/engine-scene.json`).
//! - **The re-baseline list.** `fixtures/rebaseline-e4.json` lists the pages
//!   and records allowed to differ from their reference, each with its
//!   causes and dot count ([`Rebaseline`]). It starts empty; story E4-22
//!   fills it. A listed entry that prints its reference fails, as does one
//!   whose dot count is not the two paths' difference.
//! - **The scene records.** What the current path gives is
//!   `fixtures/engine-scene.json`: each page's dots (dither, width, height,
//!   black dots and SHA-256), each compared record in `records.json`'s form,
//!   and the names of the records not compared. Run with
//!   `UPDATE_SCENE_RECORDS=1` to write it; without it the test compares and
//!   names every page and record that differs. Neither run writes
//!   `records.json`, a `.thermal.json` or `engine-print.json`.
//! - **Two paths.** While the projection path exists beside
//!   [`thermal_page`], the test runs both; for every page they draw
//!   differently it names the element kinds on the page, counts the dots
//!   that differ and writes a before and an after PNG to
//!   `target/tmp/thermal-identity/`, and names them in the failure of every
//!   page and record that differs from its reference.
//!
//! The corpus is read through `tests/support/corpus.rs`. The test needs
//! mb-printer-core and files outside the crate, so the crate archive leaves
//! it out (`Cargo.toml`, `exclude`).
#[path = "support/corpus.rs"]
mod corpus;
#[path = "support/thermal_plan.rs"]
mod plan;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use mb_printer_core::{page, raster::PackedMonoRaster};
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate};
use mb_studio_render::project::{ProjectOptions, project_page};
use mb_studio_render::store::MAX_RESOURCE_BYTES;
use mb_studio_render::v5::export;
use mb_studio_render::v5::limits::ProcessingLimits;
use mb_studio_render::v5::raster::{Dither, MonoRaster};
use mb_studio_render::v5::render;
use plan::{Case, Replay, pretty};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const SCENE_RECORDS: &str = "fixtures/engine-scene.json";
const REBASELINE: &str = "fixtures/rebaseline-e4.json";
const V6_PLANS: &str = "fixtures/engine-print.json";
const UPDATE: &str = "UPDATE_SCENE_RECORDS";

/// The causes a re-baselined page or record may give: text in an outline
/// font, laid out by the new engine (plan 3.2), and the four differences
/// decision 3 of the E4 stories adds: (a) QR codes not fitted to dots, (c)
/// shapes v5 printed through a 96 dpi SVG, (e) `cover` images and (f)
/// crops.
const CAUSES: [&str; 5] = [
    "outline-text",
    "qr-unfitted",
    "drawing-96dpi",
    "image-cover",
    "image-crop",
];

/// The compared records: those whose documents all have a v6 conversion.
const COMPARED: usize = 284;
/// The records of documents without one.
const V5_ONLY: usize = 113;

/// A page as the print path hands it to the printer module: one-bit rows
/// packed eight dots to a byte, most significant bit first, black bits set,
/// each row padded to a whole byte with white; the dither that made it; its
/// dpi and media.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MonoPage {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
    dither: String,
    dpi: u16,
    width_um: i64,
    height_um: i64,
    continuous: bool,
}

impl MonoPage {
    fn stride(&self) -> usize {
        self.width.div_ceil(8) as usize
    }

    fn dot(&self, x: u32, y: u32) -> bool {
        x < self.width
            && y < self.height
            && self.bytes[y as usize * self.stride() + x as usize / 8] & (0x80 >> (x % 8)) != 0
    }

    fn black(&self) -> u64 {
        self.bytes
            .iter()
            .map(|byte| u64::from(byte.count_ones()))
            .sum()
    }

    /// The page as the printer module reads a `MonoPage`.
    fn for_printer(&self) -> Result<page::Page, String> {
        let raster =
            PackedMonoRaster::try_new(self.width, self.height, self.bytes.clone(), u64::MAX)
                .map_err(|_| plan::print_path_error(page::PageError::InvalidPage))?;
        Ok(page::Page {
            raster,
            dpi: self.dpi,
            media: page::MediaSpec {
                width_um: self.width_um,
                height_um: self.height_um,
                continuous: self.continuous,
            },
        })
    }

    /// The page as a PNG, black on white, at its dpi.
    fn png(&self) -> Vec<u8> {
        let mut pixels = Vec::with_capacity(self.width as usize * self.height as usize);
        for y in 0..self.height {
            for x in 0..self.width {
                pixels.push(u8::from(self.dot(x, y)));
            }
        }
        let raster = MonoRaster {
            width: self.width,
            height: self.height,
            pixels,
        };
        export::png(&raster, self.dpi).unwrap()
    }
}

/// The variant names of `Dither`, spelled out as the thermal records spell
/// them (`tools/convert-v5/tests/support`).
fn dither_name(dither: Dither) -> String {
    match dither {
        Dither::Auto => "Auto".into(),
        Dither::Threshold(level) => format!("Threshold({level})"),
        Dither::Bayer2 => "Bayer2".into(),
        Dither::Bayer4 => "Bayer4".into(),
        Dither::FloydSteinberg => "FloydSteinberg".into(),
        Dither::Atkinson => "Atkinson".into(),
    }
}

/// The page's dots as the thermal records describe a raster: its dither,
/// size, black dots and the SHA-256 of the packed rows; or the error text.
fn dots(page: &Result<MonoPage, String>) -> Value {
    match page {
        Ok(page) => json!({
            "black": page.black(),
            "dither": page.dither,
            "height": page.height,
            "sha256": plan::sha256(&page.bytes),
            "width": page.width,
        }),
        Err(error) => json!({ "error": error }),
    }
}

/// Whether `dots` are the reference raster's. A reference that holds an
/// error is matched by the error text alone, since the page that failed has
/// no dither to give.
fn same_dots(dots: &Value, reference: &Value) -> bool {
    match reference.get("error") {
        Some(error) => dots.get("error") == Some(error),
        None => dots == reference,
    }
}

/// The thermal profile a page prints through: the document's first.
fn thermal_profile(
    document: &StudioDocument,
) -> Result<&mb_studio_render::model::OutputProfile, String> {
    document
        .outputs
        .iter()
        .find(|profile| serde_json::to_value(profile.kind).unwrap() == "thermal")
        .ok_or_else(|| "the document has no thermal profile".to_owned())
}

/// The Studio module's limits for a v6 render (`v6::limits` of
/// `mb-studio-wasm`): the defaults, with a resource of 50 MiB of bytes, the
/// most the store takes, as base64.
fn module_limits() -> ProcessingLimits {
    let groups = MAX_RESOURCE_BYTES.div_ceil(3);
    ProcessingLimits {
        max_resource_bytes: groups * 4,
        max_decoded_resource_bytes: groups * 3,
        ..ProcessingLimits::default()
    }
}

/// The one function this test draws every page through (task 1): the page
/// `page` of `document` as the print path hands it to the printer module,
/// through the document's thermal profile at the profile's dpi, or the
/// error text in its place. Today that path is the projection's
/// ([`projection_page`]); story E4-17 points it at the scene.
fn thermal_page(document: &StudioDocument, page: &str) -> Result<MonoPage, String> {
    projection_page(document, page)
}

/// The v6 print path of today, `renderMonoPageV6`'s (`mb-studio-wasm`): the
/// page projected onto v5 in the form the editor prints
/// (`ProjectOptions::thermal`), validated and rendered within the Studio
/// module's limits, dithered with the setting the projection writes, and
/// packed.
fn projection_page(document: &StudioDocument, page: &str) -> Result<MonoPage, String> {
    let profile = thermal_profile(document)?;
    let options = ProjectOptions {
        dpi: profile.dpi.and_then(|dpi| u16::try_from(dpi).ok()),
        thermal: true,
        store: None,
    };
    let projected = project_page(document, page, profile.id.as_str(), &options)
        .map_err(|error| error.to_string())?;
    let limits = module_limits();
    projected.validate_with_limits(&limits).map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    let options = render::options_for_document(&projected);
    let dither = dither_name(options.dither);
    let raster = render::render_with_limits(&projected, options, &limits)
        .map_err(|error| error.to_string())?;
    let bytes = raster
        .pack_msb()
        .map_err(|_| plan::print_path_error(page::PageError::InvalidPage))?;
    Ok(MonoPage {
        width: raster.width,
        height: raster.height,
        bytes,
        dither,
        dpi: projected.media.dpi,
        width_um: projected.media.width,
        height_um: projected.media.height,
        continuous: projected.media.continuous,
    })
}

/// A converted golden, its one page and the raster its thermal record says
/// that page prints.
struct Golden {
    name: String,
    document: StudioDocument,
    page: String,
    /// `v6` when the thermal record has a `v6` raster, `editor` otherwise.
    raster: &'static str,
    /// That raster, without its `reason`.
    reference: Value,
}

fn goldens() -> Vec<Golden> {
    corpus::names()
        .into_iter()
        .map(|name| {
            let document = validate(
                corpus::golden_bytes(&name),
                Container::Flat,
                &DocumentLimits::default(),
            )
            .unwrap_or_else(|errors| panic!("{name}: {errors:?}"));
            // The thermal record describes one page, as the plan records
            // print one page of each document.
            assert_eq!(document.pages.len(), 1, "{name} has one page");
            let page = document.pages[0].id.as_str().to_owned();
            let mut record = corpus::thermal_record(&name);
            let (raster, mut reference) = match record.get_mut("v6") {
                Some(v6) => ("v6", v6.take()),
                None => ("editor", record["editor"].take()),
            };
            if raster == "v6" {
                // A v6 raster is there on purpose, and says why.
                let reason = reference.as_object_mut().unwrap().remove("reason");
                assert!(
                    reason
                        .as_ref()
                        .and_then(Value::as_str)
                        .is_some_and(|reason| !reason.is_empty()),
                    "{name}: a v6 raster without its reason"
                );
            }
            Golden {
                name,
                document,
                page,
                raster,
                reference,
            }
        })
        .collect()
}

/// The kinds of the elements on a page, each once: an element's `type`, and
/// for a text the kind of font its story is set in, `text (bitmap-8x8)`
/// when every font it names is the built-in bitmap face, `text (outline
/// font)` otherwise.
fn element_kinds(document: &StudioDocument, page: &str) -> Vec<String> {
    let value = serde_json::to_value(document).unwrap();
    let builtin: BTreeSet<&str> = value["fonts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|font| font["source"]["builtin"] == "bitmap-8x8")
        .filter_map(|font| font["id"].as_str())
        .collect();
    fn fonts<'a>(value: &'a Value, found: &mut BTreeSet<&'a str>) {
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    match (key.as_str(), value) {
                        ("font", Value::String(font)) => {
                            found.insert(font);
                        }
                        _ => fonts(value, found),
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|value| fonts(value, found)),
            _ => {}
        }
    }
    let page = value["pages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == page)
        .unwrap();
    let mut kinds = BTreeSet::new();
    for element in page["elements"].as_array().unwrap() {
        let kind = element["type"].as_str().unwrap_or("unknown");
        if kind != "text" {
            kinds.insert(kind.to_owned());
            continue;
        }
        let story = value["stories"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|story| story["id"] == element["story"]);
        let mut found = BTreeSet::new();
        if let Some(story) = story {
            fonts(story, &mut found);
        }
        kinds.insert(if found.iter().all(|font| builtin.contains(font)) {
            "text (bitmap-8x8)".to_owned()
        } else {
            "text (outline font)".to_owned()
        });
    }
    kinds.into_iter().collect()
}

/// Every golden's page through [`thermal_page`] (after) and through the
/// projection path (before), drawn once for every test of this file.
struct Drawn {
    goldens: Vec<Golden>,
    after: BTreeMap<String, Result<MonoPage, String>>,
    before: BTreeMap<String, Result<MonoPage, String>>,
}

fn drawn() -> &'static Drawn {
    static DRAWN: OnceLock<Drawn> = OnceLock::new();
    DRAWN.get_or_init(|| {
        let goldens = goldens();
        let mut after = BTreeMap::new();
        let mut before = BTreeMap::new();
        for golden in &goldens {
            let first = thermal_page(&golden.document, &golden.page);
            // Two runs of the same input give the same bytes.
            assert_eq!(
                first,
                thermal_page(&golden.document, &golden.page),
                "{}: thermal_page draws differently the second time",
                golden.name
            );
            after.insert(golden.name.clone(), first);
            before.insert(
                golden.name.clone(),
                projection_page(&golden.document, &golden.page),
            );
        }
        Drawn {
            goldens,
            after,
            before,
        }
    })
}

/// The goldens' pages by corpus file, as the cases name them (`v5/<name>`).
struct GoldenPages<'a> {
    pages: &'a BTreeMap<String, Result<MonoPage, String>>,
}

impl plan::Draw for GoldenPages<'_> {
    fn page(&mut self, id: &str) -> Result<page::Page, String> {
        let name = id.strip_prefix("v5/").unwrap();
        match &self.pages[name] {
            Ok(page) => page.for_printer(),
            Err(error) => Err(error.clone()),
        }
    }
}

/// The corpus name of each document of a case, or `None` when one of them
/// has no v6 conversion.
fn corpus_names(documents: &[String], goldens: &BTreeSet<&str>) -> Option<Vec<String>> {
    documents
        .iter()
        .map(|id| {
            id.strip_prefix("v5/")
                .filter(|name| goldens.contains(name))
                .map(str::to_owned)
        })
        .collect()
}

/// Every case of the E2-02 records, as `tests/thermal_plan.rs` builds them.
fn cases() -> Vec<Case> {
    plan::cases(&plan::source_ids(&corpus::names()))
}

fn json_file(path: &str) -> Value {
    let path = corpus::workspace().join(path);
    let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The references of the records: `records.json`, by name and in order, and
/// the plans of `engine-print.json`, by name.
#[derive(Clone)]
struct References {
    records: BTreeMap<String, Value>,
    order: Vec<String>,
    v6_plans: BTreeMap<String, Value>,
}

fn references() -> References {
    let records = json_file(plan::RECORDS);
    let mut by_name = BTreeMap::new();
    let mut order = Vec::new();
    for record in records["records"].as_array().unwrap() {
        let name = record["name"].as_str().unwrap().to_owned();
        order.push(name.clone());
        by_name.insert(name, record.clone());
    }
    let v6_plans = json_file(V6_PLANS)["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| {
            (
                record["name"].as_str().unwrap().to_owned(),
                record["plan"].clone(),
            )
        })
        .collect();
    References {
        records: by_name,
        order,
        v6_plans,
    }
}

/// `fixtures/rebaseline-e4.json`: the pages (by golden name) and the records
/// (by record name) allowed to differ from their reference.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Rebaseline {
    spdx_license: String,
    description: String,
    pages: Vec<Listed>,
    records: Vec<Listed>,
}

/// One re-baselined page or record: its name, its causes ([`CAUSES`]) and
/// the dots that differ from the reference, the page's or, for a record, the
/// sum over the distinct pages of its documents, before the head fitting.
/// While the projection path exists the test counts them itself.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    name: String,
    causes: Vec<String>,
    dots: u64,
}

fn rebaseline() -> Rebaseline {
    let list: Rebaseline = serde_json::from_value(json_file(REBASELINE))
        .unwrap_or_else(|error| panic!("{REBASELINE}: {error}"));
    assert_eq!(list.spdx_license, "AGPL-3.0-or-later", "{REBASELINE}");
    assert!(!list.description.is_empty(), "{REBASELINE}");
    list
}

/// The dots that differ between two pages, laid on each other at their top
/// left corner; a page that failed differs from one that did not in all of
/// that one's black dots.
fn dots_between(before: &Result<MonoPage, String>, after: &Result<MonoPage, String>) -> u64 {
    match (before, after) {
        (Ok(before), Ok(after)) if before.width == after.width && before.height == after.height => {
            before
                .bytes
                .iter()
                .zip(&after.bytes)
                .map(|(a, b)| u64::from((a ^ b).count_ones()))
                .sum()
        }
        (Ok(before), Ok(after)) => {
            let mut count = 0;
            for y in 0..before.height.max(after.height) {
                for x in 0..before.width.max(after.width) {
                    count += u64::from(before.dot(x, y) != after.dot(x, y));
                }
            }
            count
        }
        (Ok(page), Err(_)) | (Err(_), Ok(page)) => page.black(),
        (Err(_), Err(_)) => 0,
    }
}

/// The two paths' difference on one golden's page: the dots that differ, the
/// element kinds on the page and the PNGs written, if any.
struct PathDiff {
    dots: u64,
    kinds: Vec<String>,
    pngs: Option<(PathBuf, PathBuf)>,
}

/// The goldens whose page the two paths draw differently, with their
/// difference; the before and after PNGs are written to `folder`.
fn path_diffs(
    drawn: &Drawn,
    after: &BTreeMap<String, Result<MonoPage, String>>,
    folder: Option<&Path>,
) -> BTreeMap<String, PathDiff> {
    let mut diffs = BTreeMap::new();
    for golden in &drawn.goldens {
        let (before, after) = (&drawn.before[&golden.name], &after[&golden.name]);
        if before == after {
            continue;
        }
        let pngs = folder.and_then(|folder| {
            let (Ok(before), Ok(after)) = (before, after) else {
                return None;
            };
            fs::create_dir_all(folder).unwrap();
            let paths = (
                folder.join(format!("{}-{}-before.png", golden.name, golden.page)),
                folder.join(format!("{}-{}-after.png", golden.name, golden.page)),
            );
            fs::write(&paths.0, before.png()).unwrap();
            fs::write(&paths.1, after.png()).unwrap();
            Some(paths)
        });
        diffs.insert(
            golden.name.clone(),
            PathDiff {
                dots: dots_between(before, after),
                kinds: element_kinds(&golden.document, &golden.page),
                pngs,
            },
        );
    }
    diffs
}

/// The two paths' difference on the pages of `names`, as a failure shows
/// it.
fn describe(names: &[String], diffs: &BTreeMap<String, PathDiff>, drawn: &Drawn) -> String {
    let mut lines = Vec::new();
    let mut seen = BTreeSet::new();
    for name in names {
        if !seen.insert(name) {
            continue;
        }
        let golden = drawn.goldens.iter().find(|golden| &golden.name == name);
        let page = golden.map_or("", |golden| golden.page.as_str());
        match diffs.get(name) {
            Some(diff) => {
                let pngs = diff.pngs.as_ref().map_or(String::new(), |(before, after)| {
                    format!("; before {}, after {}", before.display(), after.display())
                });
                lines.push(format!(
                    "  {name} {page}: {} dots differ from the projection path; elements: {}{pngs}",
                    diff.dots,
                    diff.kinds.join(", ")
                ));
            }
            None => lines.push(format!(
                "  {name} {page}: the projection path draws the same page"
            )),
        }
    }
    lines.join("\n")
}

/// How a page or record that differs can be re-baselined: with its entry in
/// the list, when the two paths draw its pages differently; not at all when
/// they draw them the same, since then the print path did not change it.
fn hint(name: &str, counted: Option<u64>) -> String {
    match counted {
        Some(dots) => format!(
            "  to re-baseline it, list {} in {REBASELINE} with its causes",
            json!({ "name": name, "causes": [], "dots": dots })
        ),
        None => format!("  the two paths draw its pages the same, so {REBASELINE} cannot allow it"),
    }
}

/// One page of `engine-scene.json`.
#[derive(Serialize)]
struct ScenePage {
    name: String,
    page: String,
    dots: Value,
}

/// `fixtures/engine-scene.json`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneRecords {
    spdx_license: &'static str,
    description: &'static str,
    pages: Vec<ScenePage>,
    records: Vec<Value>,
    v5_only: Vec<String>,
}

const SCENE_DESCRIPTION: &str = "What the current thermal print path gives for the corpus, story E4-16: each converted golden's page through thermal_page (its thermal profile, at its dpi), as dither, size, black dots and the SHA-256 of the packed rows; each record of fixtures/thermal-plan/records.json whose documents all have a v6 conversion, replayed from those pages and planned by mb-printer-core as the printer module plans, in that file's form; and the names of the records whose documents have none (v5Only), which tests/thermal_plan.rs guards on v5. Written by crates/mb-studio-render/tests/thermal_identity.rs with UPDATE_SCENE_RECORDS=1; byte-identical from then on. Every page and record equals its reference (its .thermal.json raster, records.json, or engine-print.json for the documents that print their v6 raster) unless fixtures/rebaseline-e4.json lists it.";

/// What one run found.
struct Report {
    problems: Vec<String>,
    /// The pages and records that differ from their reference, listed or
    /// not.
    differing: BTreeSet<String>,
    scene: SceneRecords,
    /// The records held to `records.json` and to `engine-print.json`.
    split: (usize, usize),
}

/// The checks of one run: `after` holds the pages of [`thermal_page`]
/// (`drawn.after`, or a changed copy in the mutation tests) and `cases` the
/// cases to replay. With `all_cases`, `cases` are every case, and the run
/// also checks that they are the records of `records.json`, in order, and
/// that `engine-print.json` holds the plans of exactly those that print a
/// `v6` raster. The PNGs of the two paths go to `folder`.
fn check(
    drawn: &Drawn,
    after: &BTreeMap<String, Result<MonoPage, String>>,
    cases: &[Case],
    references: &References,
    list: &Rebaseline,
    folder: Option<&Path>,
    all_cases: bool,
) -> Report {
    let mut problems = Vec::new();
    let mut differing = BTreeSet::new();
    let diffs = path_diffs(drawn, after, folder);
    let golden_names: BTreeSet<&str> = drawn
        .goldens
        .iter()
        .map(|golden| golden.name.as_str())
        .collect();
    let v6_goldens: BTreeSet<&str> = drawn
        .goldens
        .iter()
        .filter(|golden| golden.raster == "v6")
        .map(|golden| golden.name.as_str())
        .collect();
    let listed_pages: BTreeMap<&str, &Listed> = list
        .pages
        .iter()
        .map(|listed| (listed.name.as_str(), listed))
        .collect();
    let listed_records: BTreeMap<&str, &Listed> = list
        .records
        .iter()
        .map(|listed| (listed.name.as_str(), listed))
        .collect();

    // The list: known causes, a dot count, names in order and each once.
    for (kind, entries) in [("page", &list.pages), ("record", &list.records)] {
        for listed in entries.iter() {
            if listed.causes.is_empty()
                || listed
                    .causes
                    .iter()
                    .any(|cause| !CAUSES.contains(&cause.as_str()))
            {
                problems.push(format!(
                    "{REBASELINE}: {kind} {}: causes {:?} are not among {CAUSES:?}",
                    listed.name, listed.causes
                ));
            }
            if listed.dots == 0 {
                problems.push(format!(
                    "{REBASELINE}: {kind} {}: no dot differs",
                    listed.name
                ));
            }
        }
        let names: Vec<&str> = entries.iter().map(|listed| listed.name.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if names != sorted {
            problems.push(format!(
                "{REBASELINE}: the {kind}s are not in byte order of their names, each once"
            ));
        }
    }
    for name in listed_pages.keys() {
        if !golden_names.contains(name) {
            problems.push(format!(
                "{REBASELINE}: page {name} is not a page of the corpus"
            ));
        }
    }
    for name in listed_records.keys() {
        let documents: Option<Vec<String>> = references
            .records
            .get(*name)
            .and_then(|record| serde_json::from_value(record["documents"].clone()).ok());
        if documents
            .and_then(|documents| corpus_names(&documents, &golden_names))
            .is_none()
        {
            problems.push(format!(
                "{REBASELINE}: record {name} is not a compared record"
            ));
        }
    }

    // The pages, against their thermal records.
    let mut scene_pages = Vec::new();
    for golden in &drawn.goldens {
        let page = &after[&golden.name];
        let dots = dots(page);
        let listed = listed_pages.get(golden.name.as_str());
        if same_dots(&dots, &golden.reference) {
            if listed.is_some() {
                problems.push(format!(
                    "page {}: {REBASELINE} lists it, but it prints its {} raster",
                    golden.name, golden.raster
                ));
            }
        } else {
            differing.insert(format!("page {}", golden.name));
            match listed {
                None => problems.push(format!(
                    "page {} differs from its {} raster\n  recorded: {}\n  today:    {dots}\n{}\n{}",
                    golden.name,
                    golden.raster,
                    golden.reference,
                    describe(std::slice::from_ref(&golden.name), &diffs, drawn),
                    hint(&golden.name, diffs.get(&golden.name).map(|diff| diff.dots)),
                )),
                Some(listed) => {
                    let counted = diffs.get(&golden.name).map(|diff| diff.dots);
                    if counted.is_some_and(|dots| dots != listed.dots) {
                        problems.push(format!(
                            "page {}: {REBASELINE} gives {} dots, the two paths differ in {}",
                            golden.name,
                            listed.dots,
                            counted.unwrap()
                        ));
                    }
                }
            }
        }
        // While the paths draw differently, the projection path still
        // prints the reference, so its page is the one before.
        if drawn.before[&golden.name] != *page
            && !same_dots(&self::dots(&drawn.before[&golden.name]), &golden.reference)
        {
            problems.push(format!(
                "page {}: the projection path no longer prints its {} raster",
                golden.name, golden.raster
            ));
        }
        scene_pages.push(ScenePage {
            name: golden.name.clone(),
            page: golden.page.clone(),
            dots,
        });
    }

    // The records.
    let mut replay = Replay::new(GoldenPages { pages: after });
    let mut scene_records = Vec::new();
    let mut v5_only = Vec::new();
    let mut split = (0, 0);
    for case in cases {
        let Some(names) = corpus_names(&case.documents, &golden_names) else {
            v5_only.push(case.name.clone());
            continue;
        };
        let prints_v6 = names.iter().any(|name| v6_goldens.contains(name.as_str()));
        if prints_v6 {
            split.1 += 1;
        } else {
            split.0 += 1;
        }
        let record = serde_json::to_value(replay.record(case)).unwrap();
        let Some(recorded) = references.records.get(&case.name) else {
            problems.push(format!(
                "record {}: {} has no record of that name",
                case.name,
                plan::RECORDS
            ));
            scene_records.push(record);
            continue;
        };
        // The inputs are the record's: documents, model, options and call.
        for key in ["call", "documents", "model", "options"] {
            if record[key] != recorded[key] {
                problems.push(format!(
                    "record {}: its {key} is {} in the case list, {} in {}",
                    case.name,
                    record[key],
                    recorded[key],
                    plan::RECORDS
                ));
            }
        }
        let (same, expected, file) = if prints_v6 {
            match references.v6_plans.get(&case.name) {
                Some(plan) => (record["plan"] == *plan, json!({ "plan": plan }), V6_PLANS),
                None => {
                    problems.push(format!(
                        "record {}: {V6_PLANS} has no plan for it, and it prints a v6 raster",
                        case.name
                    ));
                    (false, Value::Null, V6_PLANS)
                }
            }
        } else {
            let outputs = |value: &Value| json!({ "head": value.get("head"), "heads": value.get("heads"), "plan": value["plan"] });
            (
                outputs(&record) == outputs(recorded),
                outputs(recorded),
                plan::RECORDS,
            )
        };
        let listed = listed_records.get(case.name.as_str());
        if same {
            if listed.is_some() {
                problems.push(format!(
                    "record {}: {REBASELINE} lists it, but it gives its reference in {file}",
                    case.name
                ));
            }
        } else if !expected.is_null() {
            differing.insert(format!("record {}", case.name));
            // The dots of the distinct pages the two paths draw
            // differently; none when they draw every page the same.
            let distinct: BTreeSet<&String> = names.iter().collect();
            let counts: Vec<u64> = distinct
                .iter()
                .filter_map(|name| diffs.get(*name).map(|diff| diff.dots))
                .collect();
            let counted = (!counts.is_empty()).then(|| counts.iter().sum::<u64>());
            match listed {
                None => problems.push(format!(
                    "record {} differs from {file}\n  recorded: {expected}\n  today:    {}\n{}\n{}",
                    case.name,
                    if prints_v6 {
                        json!({ "plan": record["plan"] })
                    } else {
                        json!({ "head": record.get("head"), "heads": record.get("heads"), "plan": record["plan"] })
                    },
                    describe(&names, &diffs, drawn),
                    hint(&case.name, counted),
                )),
                Some(listed) => {
                    if counted.is_some_and(|dots| dots != listed.dots) {
                        problems.push(format!(
                            "record {}: {REBASELINE} gives {} dots, the two paths differ in {}",
                            case.name,
                            listed.dots,
                            counted.unwrap()
                        ));
                    }
                }
            }
        }
        scene_records.push(record);
    }

    if all_cases {
        // The cases are the records, in order.
        let names: Vec<&str> = cases.iter().map(|case| case.name.as_str()).collect();
        if names != references.order {
            problems.push(format!(
                "the case list is not the records of {} in order",
                plan::RECORDS
            ));
        }
        let case_names: BTreeSet<&str> = names.iter().copied().collect();
        for name in &references.order {
            if !case_names.contains(name.as_str()) {
                problems.push(format!(
                    "record {name} of {} is not in the case list",
                    plan::RECORDS
                ));
            }
        }
        // engine-print.json holds the plans of exactly the records that
        // print a v6 raster.
        let printing_v6: BTreeSet<&String> = cases
            .iter()
            .filter(|case| {
                corpus_names(&case.documents, &golden_names).is_some_and(|names| {
                    names.iter().any(|name| v6_goldens.contains(name.as_str()))
                })
            })
            .map(|case| &case.name)
            .collect();
        let planned: BTreeSet<&String> = references.v6_plans.keys().collect();
        if printing_v6 != planned {
            problems.push(format!(
                "{V6_PLANS} holds the plans of {} records, not those of the {} records that print a v6 raster",
                planned.len(),
                printing_v6.len()
            ));
        }
    }

    Report {
        problems,
        differing,
        scene: SceneRecords {
            spdx_license: "AGPL-3.0-or-later",
            description: SCENE_DESCRIPTION,
            pages: scene_pages,
            records: scene_records,
            v5_only,
        },
        split,
    }
}

/// Compares the written scene records with today's, entry by entry, so that
/// a change names every page and record it touches.
fn compare_scene_records(text: &str, problems: &mut Vec<String>) {
    let Ok(written) = fs::read_to_string(corpus::workspace().join(SCENE_RECORDS)) else {
        problems.push(format!(
            "{SCENE_RECORDS} is missing; run with {UPDATE}=1 to write it"
        ));
        return;
    };
    if written == text {
        return;
    }
    let before: Value = serde_json::from_str(&written).unwrap_or(Value::Null);
    let today: Value = serde_json::from_str(text).unwrap();
    let mut named = false;
    for key in ["pages", "records"] {
        let by_name = |file: &Value| -> BTreeMap<String, Value> {
            file[key]
                .as_array()
                .into_iter()
                .flatten()
                .map(|item| (item["name"].as_str().unwrap_or("").to_owned(), item.clone()))
                .collect()
        };
        let (old, new) = (by_name(&before), by_name(&today));
        for (name, value) in &new {
            match old.get(name) {
                None => problems.push(format!("{SCENE_RECORDS}: {key} {name} is new")),
                Some(previous) if previous != value => problems.push(format!(
                    "{SCENE_RECORDS}: {key} {name} differs\n  written: {previous}\n  today:   {value}"
                )),
                Some(_) => continue,
            }
            named = true;
        }
        for name in old.keys().filter(|name| !new.contains_key(*name)) {
            problems.push(format!("{SCENE_RECORDS}: {key} {name} is gone"));
            named = true;
        }
    }
    if before["v5Only"] != today["v5Only"] {
        problems.push(format!("{SCENE_RECORDS}: the records not compared differ"));
        named = true;
    }
    if !named {
        problems.push(format!(
            "{SCENE_RECORDS} differs from today's output outside its entries (order or layout)"
        ));
    }
}

/// The folder of the before and after PNGs.
fn png_folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(name)
}

#[test]
fn every_compared_record_prints_its_reference_through_the_current_path() {
    let drawn = drawn();
    let cases = cases();
    let folder = png_folder("thermal-identity");
    let _ = fs::remove_dir_all(&folder);
    let report = check(
        drawn,
        &drawn.after,
        &cases,
        &references(),
        &rebaseline(),
        Some(&folder),
        true,
    );
    let mut problems = report.problems;
    let compared = report.split.0 + report.split.1;
    if (compared, report.scene.v5_only.len()) != (COMPARED, V5_ONLY) {
        problems.push(format!(
            "{compared} records have documents that all have a v6 conversion and {} do not, where {COMPARED} and {V5_ONLY} are expected",
            report.scene.v5_only.len()
        ));
    }
    eprintln!(
        "{} pages compared with their thermal records; {compared} records compared, {} with {} and {} with {V6_PLANS}; {} records not compared",
        report.scene.pages.len(),
        report.split.0,
        plan::RECORDS,
        report.split.1,
        report.scene.v5_only.len()
    );
    let text = pretty(&report.scene);
    if std::env::var_os(UPDATE).is_some() {
        fs::write(corpus::workspace().join(SCENE_RECORDS), &text).unwrap();
    } else {
        compare_scene_records(&text, &mut problems);
    }
    assert!(
        problems.is_empty(),
        "{}\n{} pages and records differ from their reference. Run with {UPDATE}=1 to write {SCENE_RECORDS} after a change meant to change what prints; list each change in {REBASELINE}.",
        problems.join("\n"),
        report.differing.len()
    );
}

/// The acceptance criterion read from the files alone: every page and record
/// of `engine-scene.json` that the list does not name equals the reference
/// it is compared with. A run that writes the file checks the references
/// itself, while this test could read the file half written.
#[test]
fn the_scene_records_equal_their_references() {
    if std::env::var_os(UPDATE).is_some() {
        return;
    }
    let scene = json_file(SCENE_RECORDS);
    let references = references();
    let list = rebaseline();
    let listed: BTreeSet<&str> = list
        .records
        .iter()
        .chain(&list.pages)
        .map(|listed| listed.name.as_str())
        .collect();
    let goldens = corpus::names();
    let golden_names: BTreeSet<&str> = goldens.iter().map(String::as_str).collect();
    let mut v6_goldens = BTreeSet::new();
    let pages = scene["pages"].as_array().unwrap();
    assert_eq!(pages.len(), goldens.len());
    for page in pages {
        let name = page["name"].as_str().unwrap();
        let mut record = corpus::thermal_record(name);
        let reference = match record.get_mut("v6") {
            Some(v6) => {
                v6_goldens.insert(name.to_owned());
                v6.as_object_mut().unwrap().remove("reason");
                v6.take()
            }
            None => record["editor"].take(),
        };
        if !listed.contains(name) {
            assert!(same_dots(&page["dots"], &reference), "page {name}");
        }
    }
    let records = scene["records"].as_array().unwrap();
    let mut split = (0, 0);
    for record in records {
        let name = record["name"].as_str().unwrap();
        let recorded = &references.records[name];
        let documents: Vec<String> = serde_json::from_value(record["documents"].clone()).unwrap();
        let names = corpus_names(&documents, &golden_names).unwrap();
        if names.iter().any(|name| v6_goldens.contains(name)) {
            split.1 += 1;
            for key in ["call", "documents", "model", "options"] {
                assert_eq!(record[key], recorded[key], "record {name}: {key}");
            }
            if !listed.contains(name) {
                assert_eq!(
                    record["plan"], references.v6_plans[name],
                    "record {name}: {V6_PLANS}"
                );
            }
        } else {
            split.0 += 1;
            if !listed.contains(name) {
                assert_eq!(record, recorded, "record {name}: {}", plan::RECORDS);
            }
        }
    }
    assert_eq!(split.0 + split.1, COMPARED);
    assert_eq!(split.1, references.v6_plans.len());
    let v5_only = scene["v5Only"].as_array().unwrap();
    assert_eq!(v5_only.len(), V5_ONLY);
    assert_eq!(records.len() + v5_only.len(), references.order.len());
}

/// The cases of a corpus file.
fn cases_of(name: &str) -> Vec<Case> {
    let id = format!("v5/{name}");
    cases()
        .into_iter()
        .filter(|case| case.documents.contains(&id))
        .collect()
}

/// `after` with one dot of `name`'s page turned over, in the middle of the
/// page.
fn one_dot_changed(name: &str) -> BTreeMap<String, Result<MonoPage, String>> {
    let mut after = drawn().after.clone();
    let page = after.get_mut(name).unwrap().as_mut().unwrap();
    let (x, y) = (page.width / 2, page.height / 2);
    let stride = page.stride();
    page.bytes[y as usize * stride + x as usize / 8] ^= 0x80 >> (x % 8);
    after
}

/// The mutation run of the acceptance criteria: one dot of one golden's
/// output changed fails the test, naming the page and every record that
/// prints it, and only those.
#[test]
fn a_changed_dot_fails_with_the_page_and_the_records_that_print_it() {
    let drawn = drawn();
    let cases = cases_of("example-label");
    let report = check(
        drawn,
        &one_dot_changed("example-label"),
        &cases,
        &references(),
        &Rebaseline::default(),
        None,
        false,
    );
    let problems = report.problems.join("\n");
    assert!(
        report.differing.contains("page example-label"),
        "{problems}"
    );
    for name in [
        "defaults v5/example-label m02-pro",
        "copies-3-density-8 v5/example-label ql-1100",
        "batch-copies-2 v5/example-label+v5/atelier-products ql-1110nwb",
    ] {
        assert!(
            report.differing.contains(&format!("record {name}")),
            "{name}: {problems}"
        );
        assert!(problems.contains(&format!("record {name} differs from")));
    }
    // A record whose plan is refused before any dot matters, as the P12's
    // "canvas is too large", does not change.
    assert!(
        !report
            .differing
            .contains("record defaults v5/example-label p12")
    );
    assert!(
        report
            .differing
            .iter()
            .all(|name| name.contains("example-label"))
    );
    assert_eq!(report.problems.len(), report.differing.len());
}

/// The mutation run of the acceptance criteria: a record whose model or
/// call is changed, in the case list or in `records.json`, fails the test
/// with the record's name.
#[test]
fn a_changed_model_or_call_fails_with_the_record_s_name() {
    let drawn = drawn();
    let all = cases();
    let find = |name: &str| all.iter().find(|case| case.name == name).unwrap().clone();
    // In the case list: the call, and the model with the name kept.
    let mut batch = find("batch-copies-2 v5/example-label ql-1100");
    batch.batch = false;
    let mut model = find("defaults v5/colours m03");
    model.model = "m04s-53";
    // In the references: a model, of a record held to records.json and of
    // one held to engine-print.json, and a call.
    let mut references = references();
    for (name, key, value) in [
        ("defaults v5/text m110", "model", json!("m03")),
        ("defaults v5/images pm241", "model", json!("m110")),
        (
            "batch-copies-2 v5/media-continuous-fixed ql-1110nwb",
            "call",
            json!("single"),
        ),
    ] {
        references.records.get_mut(name).unwrap()[key] = value;
    }
    let cases = [
        batch,
        model,
        find("defaults v5/text m110"),
        find("defaults v5/images pm241"),
        find("batch-copies-2 v5/media-continuous-fixed ql-1110nwb"),
    ];
    let report = check(
        drawn,
        &drawn.after,
        &cases,
        &references,
        &Rebaseline::default(),
        None,
        false,
    );
    for (case, key) in cases
        .iter()
        .zip(["call", "model", "model", "model", "call"])
    {
        let prefix = format!("record {}: its {key} is ", case.name);
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.starts_with(&prefix)),
            "{prefix}\n{}",
            report.problems.join("\n")
        );
    }
    // The changed call and model in the case list also change what prints.
    assert!(
        report
            .differing
            .contains("record batch-copies-2 v5/example-label ql-1100")
    );
    assert!(report.differing.contains("record defaults v5/colours m03"));
}

/// The list allows exactly what it lists: with one dot changed, listing the
/// page and the records that print it, with their dot counts, passes and
/// writes the before and after PNGs; a wrong count, an unknown cause or
/// name, a record that is not compared and a listed record that gives its
/// reference fail.
#[test]
fn the_rebaseline_list_allows_exactly_what_it_lists() {
    let drawn = drawn();
    let name = "media-round";
    let after = one_dot_changed(name);
    let cases = cases_of(name);
    let references = references();
    let unlisted = check(
        drawn,
        &after,
        &cases,
        &references,
        &Rebaseline::default(),
        None,
        false,
    );
    assert!(!unlisted.differing.is_empty());
    let entry = |name: &str, dots: u64| Listed {
        name: name.to_owned(),
        causes: vec!["drawing-96dpi".to_owned()],
        dots,
    };
    let mut list = Rebaseline::default();
    for differing in &unlisted.differing {
        if let Some(page) = differing.strip_prefix("page ") {
            list.pages.push(entry(page, 1));
        } else {
            list.records
                .push(entry(differing.strip_prefix("record ").unwrap(), 1));
        }
    }
    list.records.sort_by(|a, b| a.name.cmp(&b.name));
    let folder = png_folder("thermal-identity-mutants");
    let _ = fs::remove_dir_all(&folder);
    let listed = check(
        drawn,
        &after,
        &cases,
        &references,
        &list,
        Some(&folder),
        false,
    );
    assert!(listed.problems.is_empty(), "{}", listed.problems.join("\n"));
    assert_eq!(listed.differing, unlisted.differing);
    // The PNGs are the page before and after, at its size.
    let page = drawn.after[name].as_ref().unwrap();
    for side in ["before", "after"] {
        let png = fs::read(folder.join(format!("{name}-page-1-{side}.png"))).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..20], page.width.to_be_bytes());
        assert_eq!(&png[20..24], page.height.to_be_bytes());
    }

    let failing = |change: &dyn Fn(&mut Rebaseline), expected: &str| {
        let mut wrong = list.clone();
        change(&mut wrong);
        let report = check(drawn, &after, &cases, &references, &wrong, None, false);
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.contains(expected)),
            "{expected}:\n{}",
            report.problems.join("\n")
        );
    };
    failing(
        &|list| list.pages[0].dots = 2,
        &format!("page {name}: {REBASELINE} gives 2 dots, the two paths differ in 1"),
    );
    failing(
        &|list| list.records[0].causes = vec!["ink".to_owned()],
        "causes [\"ink\"] are not among",
    );
    failing(
        &|list| list.pages.push(entry("not-a-golden", 1)),
        "page not-a-golden is not a page of the corpus",
    );
    failing(
        &|list| list.pages.insert(0, entry("colours", 1)),
        "page colours: fixtures/rebaseline-e4.json lists it, but it prints its",
    );
    failing(
        &|list| {
            list.records.remove(0);
        },
        "differs from",
    );
    failing(
        &|list| list.records.push(entry("defaults golden/text p12", 1)),
        "record defaults golden/text p12 is not a compared record",
    );
    failing(
        &|list| list.records.push(entry("no such record", 1)),
        "record no such record is not a compared record",
    );
}
