// SPDX-License-Identifier: AGPL-3.0-or-later
//! What `tests/scene.rs`, `tests/scene_corpus.rs` and `tests/scene_text.rs`
//! share (story E4-04):
//! the scene of every page of a set of documents, held to its fixture in
//! `fixtures/scene/<set>/<document>.json`, which `UPDATE_SCENES=1` writes
//! again.
//!
//! Each page is drawn through the document's default output (`defaultOutput`,
//! else the first) when that profile outputs the page, else through the
//! first profile that does, without a record, as a design prints when it is
//! given none (rule 8 of `schema/studio-v6.md`), and with
//! `scene::build_page_partial_by_id`, so that each element the scene does not draw
//! yet is listed under `pending` with its empty group in place. Fixture files
//! that no document of the set gives fail the test. `codes` draws a scene's
//! barcodes and QR codes to dots (story E4-08).

#![allow(dead_code)]

pub mod codes;
pub mod text;

use std::fs;
use std::path::{Path, PathBuf};

use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{PageScene, SceneOptions, build_page_partial_by_id};
use serde::Serialize;

/// A document of a set: its name, which names its fixture, and the document.
pub struct Named {
    pub name: String,
    pub document: StudioDocument,
}

/// The document of a flat `.mbs.json` file, validated.
pub fn read_document(path: &Path) -> StudioDocument {
    let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{}: {errors:?}", path.display()))
}

/// Every document of `folder` whose file name ends in `suffix`, named by the
/// rest of its file name, in name order.
pub fn read_documents(folder: &Path, suffix: &str) -> Vec<Named> {
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("{}: {error}", folder.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_str().is_some_and(|text| text.ends_with(suffix)))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| Named {
            name: path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(suffix))
                .unwrap()
                .to_owned(),
            document: read_document(&path),
        })
        .collect()
}

/// The profile a page of a fixture is drawn through.
pub fn profile_for<'d>(document: &'d StudioDocument, page: &str) -> &'d str {
    let outputs = |profile: &&mb_studio_render::model::OutputProfile| {
        profile.pages.is_empty() || profile.pages.iter().any(|id| id.as_str() == page)
    };
    let default = document
        .default_output
        .as_ref()
        .and_then(|id| document.outputs.iter().find(|profile| profile.id == *id))
        .or(document.outputs.first());
    default
        .filter(outputs)
        .or_else(|| document.outputs.iter().find(outputs))
        .map(|profile| profile.id.as_str())
        .unwrap_or_else(|| panic!("no profile outputs page {page}"))
}

/// An element the scene does not draw yet.
#[derive(Serialize)]
pub struct Pending {
    pub element: usize,
    pub code: &'static str,
}

/// One page of a fixture.
#[derive(Serialize)]
pub struct PageFixture {
    pub page: String,
    pub profile: String,
    pub pending: Vec<Pending>,
    pub scene: PageScene,
}

/// A fixture: the pages of one document, in its order.
#[derive(Serialize)]
pub struct Fixture {
    pub pages: Vec<PageFixture>,
}

/// The fixture of a document: the scene of each of its pages.
pub fn fixture(named: &Named) -> Fixture {
    fixture_with(named, &SceneOptions::default())
}

/// The fixture of a document whose scenes are built with `options`, such as
/// a package's document, whose resources are in a store (story E4-12).
pub fn fixture_with(named: &Named, options: &SceneOptions<'_>) -> Fixture {
    let document = &named.document;
    let pages = document
        .pages
        .iter()
        .map(|page| {
            let profile = profile_for(document, page.id.as_str());
            let (scene, pending) =
                build_page_partial_by_id(document, page.id.as_str(), profile, options)
                    .unwrap_or_else(|error| {
                        panic!("{} page {}: {error}", named.name, page.id.as_str())
                    });
            PageFixture {
                page: page.id.to_string(),
                profile: profile.to_owned(),
                pending: pending
                    .into_iter()
                    .map(|error| Pending {
                        element: error.element.unwrap(),
                        code: error.code.as_str(),
                    })
                    .collect(),
                scene,
            }
        })
        .collect();
    Fixture { pages }
}

/// A fixture's text: its JSON, indented by two spaces, ended by a line feed.
pub fn fixture_text(fixture: &Fixture) -> String {
    let mut text = serde_json::to_string_pretty(fixture).unwrap();
    text.push('\n');
    text
}

/// The folder of a set's fixtures.
pub fn fixture_folder(set: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/scene")
        .join(set)
}

/// Holds every document of a set to its fixture, in a build that cannot lay
/// text out (the crate archive's, without `text-layout`): every item but
/// the text frames', whose groups are held to their place and their clip,
/// and every pending element but a text frame (story E4-12). The fixtures
/// are written by a build with `text-layout` ([`check_set`]).
pub fn check_set_but_text(set: &str, documents: &[Named]) {
    let folder = fixture_folder(set);
    for named in documents {
        let path = folder.join(format!("{}.json", named.name));
        let text =
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut stored: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut built = serde_json::to_value(fixture(named)).unwrap();
        for value in [&mut stored, &mut built] {
            for (page, fixture) in named
                .document
                .pages
                .iter()
                .zip(value["pages"].as_array_mut().unwrap())
            {
                let texts: Vec<u64> = page
                    .elements
                    .iter()
                    .enumerate()
                    .filter(|(_, element)| serde_json::to_value(element).unwrap()["type"] == "text")
                    .map(|(index, _)| index as u64)
                    .collect();
                let is_text = |value: &serde_json::Value| {
                    value["element"]
                        .as_u64()
                        .is_some_and(|index| texts.contains(&index))
                };
                fixture["pending"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|pending| !is_text(pending));
                for item in fixture["scene"]["items"].as_array_mut().unwrap() {
                    if item["type"] == "group" && is_text(item) {
                        item["items"] = serde_json::Value::Array(Vec::new());
                    }
                }
            }
        }
        assert!(
            stored == built,
            "the scene of {} differs from fixtures/scene/{set}/ but for its text",
            named.name
        );
    }
}

/// Holds every document of a set to its fixture, or writes the fixtures with
/// `UPDATE_SCENES=1`; fails on a fixture that no document gives.
pub fn check_set(set: &str, documents: &[Named]) {
    check_set_with(set, documents, &SceneOptions::default());
}

/// [`check_set`], with the scenes built with `options`.
pub fn check_set_with(set: &str, documents: &[Named], options: &SceneOptions<'_>) {
    let folder = fixture_folder(set);
    let update = std::env::var_os("UPDATE_SCENES").is_some_and(|value| value == "1");
    if update {
        fs::create_dir_all(&folder).unwrap();
    }
    let mut differ = Vec::new();
    for named in documents {
        let text = fixture_text(&fixture_with(named, options));
        let path = folder.join(format!("{}.json", named.name));
        if update {
            fs::write(&path, &text).unwrap();
        } else if fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            differ.push(named.name.clone());
        }
    }
    let expected: Vec<String> = documents
        .iter()
        .map(|named| format!("{}.json", named.name))
        .collect();
    let mut stale = Vec::new();
    for entry in fs::read_dir(&folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".json") && !expected.contains(&name) {
            stale.push(name);
        }
    }
    assert!(
        differ.is_empty(),
        "the scenes of {differ:?} differ from fixtures/scene/{set}/ (UPDATE_SCENES=1 writes them)"
    );
    assert!(
        stale.is_empty(),
        "fixtures/scene/{set}/ holds {stale:?}, which no document gives"
    );
}
