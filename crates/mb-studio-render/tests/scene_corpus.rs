// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-04 on the corpus: every page of the 18 converted goldens builds
//! the scene that `fixtures/scene/corpus/` holds, and in the `groups` golden
//! each child's alpha is its own opacity times its groups'. Story E4-08 on
//! it: every QR code the goldens draw has the npm package's matrix, and
//! every code prints the dots v5 prints, but for the cells where an unfitted
//! QR code's npm matrix is not the `qrcode` crate's.
//!
//! The goldens are read from `tools/convert-v5/fixtures/expected/`, through
//! [`corpus`] alone, so that E3-46's move to `fixtures/v6/corpus/` changes
//! one path. The crate archive does not hold that folder, so it leaves this
//! test out (`Cargo.toml`, `exclude`).
#![cfg(feature = "model")]

mod scene_support;

use std::path::PathBuf;

use mb_studio_render::scene::{Group, Item, PageScene, SceneOptions, build_page_partial_by_id};
use serde_json::Value;

use scene_support::codes::{matrix_hash, qr_codes};
use scene_support::{Named, check_set, fixture, read_documents};

/// The folder of the converted goldens.
fn corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/convert-v5/fixtures/expected")
}

fn goldens() -> Vec<Named> {
    let documents = read_documents(&corpus(), ".mbs.json");
    assert_eq!(documents.len(), 18);
    documents
}

#[test]
fn every_page_of_the_corpus_builds_its_fixture_scene() {
    check_set("corpus", &goldens());
}

/// Every corpus scene reads back from its JSON form as the same scene, to
/// the last bit of every coordinate: the paths of `shapes-drawn` among them.
#[test]
fn every_corpus_scene_reads_back_from_its_json_form_exactly() {
    for named in goldens() {
        for page in fixture(&named).pages {
            let read = PageScene::from_json(&page.scene.to_json()).unwrap();
            assert_eq!(read, page.scene, "{} page {}", named.name, page.page);
        }
    }
}

/// In the `groups` golden, `outer` (800) holds `outer-rect` and `inner`
/// (500), which holds `inner-ellipse` (600) and `inner-text`; `interleaved`
/// (1000) holds `first` and `last`, with `between` drawn between them; the
/// children of the hidden group are not drawn, and those of the locked one
/// are locked.
#[test]
fn each_child_of_the_groups_golden_has_its_own_opacity_times_its_groups() {
    let named = goldens()
        .into_iter()
        .find(|named| named.name == "groups")
        .unwrap();
    let document = &named.document;
    let (scene, pending) =
        build_page_partial_by_id(document, "page-1", "thermal", &SceneOptions::default()).unwrap();
    let page = &document.pages[0];
    let id = |group: &Group| {
        let index = group.element.unwrap();
        serde_json::to_value(&page.elements[index]).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let mut alphas = Vec::new();
    let mut drawn = Vec::new();
    for item in &scene.items {
        let Item::Group(group) = item else {
            panic!("not an element's group: {item:?}");
        };
        drawn.push((id(group), group.locked));
        for item in &group.items {
            let Item::Shape(shape) = item else {
                panic!("not a shape: {item:?}");
            };
            alphas.push((id(group), shape.alpha));
        }
    }
    let alphas: Vec<(&str, u16)> = alphas
        .iter()
        .map(|(name, alpha)| (name.as_str(), *alpha))
        .collect();
    assert_eq!(
        alphas,
        [
            // 1000 x 800 / 1000.
            ("outer-rect", 800),
            // 600 x 500 / 1000 = 300, then 300 x 800 / 1000.
            ("inner-ellipse", 240),
            ("first", 1000),
            ("between", 1000),
            ("last", 1000),
            ("locked-child", 1000),
        ]
    );
    let drawn: Vec<(&str, bool)> = drawn
        .iter()
        .map(|(name, locked)| (name.as_str(), *locked))
        .collect();
    assert_eq!(
        drawn,
        [
            ("outer-rect", false),
            ("inner-ellipse", false),
            ("inner-text", false),
            ("first", false),
            ("between", false),
            ("last", false),
            ("locked-child", true),
            ("locked-locked", true),
            ("zone-inherits", false),
            ("zone-own", false),
        ]
    );
    // The texts are drawn by stories E4-11 and E4-12.
    assert_eq!(pending.len(), 4);
    // No group item has an opacity, in the scene's JSON form either.
    fn no_group_opacity(value: &Value) {
        match value {
            Value::Object(object) => {
                if object.get("type").and_then(Value::as_str) == Some("group") {
                    assert!(!object.contains_key("alpha") && !object.contains_key("opacity"));
                }
                object.values().for_each(no_group_opacity);
            }
            Value::Array(values) => values.iter().for_each(no_group_opacity),
            _ => {}
        }
    }
    no_group_opacity(&serde_json::from_str(&scene.to_json()).unwrap());
}

/// Every QR code the goldens draw has the npm package's matrix for its data
/// and level (`fixtures/qr/npm-qrcode.json`, `documents`): the five goldens
/// with a QR code on show, the `groups` golden's being inside a hidden
/// group.
#[test]
fn every_corpus_qr_code_has_the_npm_matrix() {
    let npm: Value = serde_json::from_str(include_str!("../fixtures/qr/npm-qrcode.json")).unwrap();
    let cases = npm["documents"].as_array().unwrap();
    let mut drawn = Vec::new();
    for named in goldens() {
        for page in fixture(&named).pages {
            for (data, level, rows) in qr_codes(&page.scene) {
                let case = cases
                    .iter()
                    .find(|case| case["data"] == data.as_str() && case["errorCorrection"] == level)
                    .unwrap_or_else(|| panic!("{}: {data} {level}", named.name));
                assert_eq!(rows.len() as u64, case["size"].as_u64().unwrap());
                assert!(rows.iter().all(|row| row.len() == rows.len()));
                assert_eq!(
                    matrix_hash(&rows),
                    case["modules"].as_str().unwrap(),
                    "{}: {data}",
                    named.name
                );
                drawn.push(format!("{} {data} {level}", named.name));
            }
        }
    }
    assert_eq!(
        drawn,
        [
            "atelier-products {{reference}} M",
            "common common M",
            "elements https://makersbrain.com/l L",
            "elements https://makersbrain.com/m M",
            "elements https://makersbrain.com/q Q",
            "elements https://makersbrain.com/h H",
            "example-label {{qr}} M",
            "product-label {{qr}} M",
            "template {{name}} M",
        ]
    );
}

#[cfg(feature = "v5")]
mod against_v5 {
    //! The goldens' codes, drawn to dots from their scenes, against the dots
    //! v5 prints for them.

    use mb_studio_render::scene::{Code, Geometry, Item, PageScene, Shape};
    use qrcode::{EcLevel, QrCode};

    use super::goldens;
    use crate::scene_support::codes::against_v5::{compare, differences};
    use crate::scene_support::profile_for;

    /// The `qrcode` crate's matrix for the data at the level, which v5
    /// draws for an unfitted QR code, row by row.
    fn crate_matrix(data: &str, level: &str) -> Vec<String> {
        let level = match level {
            "L" => EcLevel::L,
            "M" => EcLevel::M,
            "Q" => EcLevel::Q,
            _ => EcLevel::H,
        };
        let code = QrCode::with_error_correction_level(data.as_bytes(), level).unwrap();
        let size = code.width();
        (0..size)
            .map(|y| {
                (0..size)
                    .map(|x| match code[(x, y)] {
                        qrcode::Color::Dark => '1',
                        qrcode::Color::Light => '0',
                    })
                    .collect()
            })
            .collect()
    }

    /// The scene with each unfitted QR code's npm matrix replaced by the
    /// `qrcode` crate's, which has its size in every corpus code; and the
    /// codes whose matrix changed.
    fn with_crate_matrices(scene: &PageScene) -> (PageScene, Vec<String>) {
        let mut scene = scene.clone();
        let mut changed = Vec::new();
        for item in &mut scene.items {
            let Item::Group(element) = item else { continue };
            for item in &mut element.items {
                let Item::Group(group) = item else { continue };
                let Some(Code::Qr {
                    data,
                    error_correction,
                    fit_to_box: false,
                    ..
                }) = &group.code
                else {
                    continue;
                };
                let level = format!("{error_correction:?}");
                let matrix = crate_matrix(data, &level);
                let name = format!("{data} {level}");
                for item in &mut group.items {
                    if let Item::Shape(Shape {
                        geometry: Geometry::Modules { dark, .. },
                        ..
                    }) = item
                    {
                        assert_eq!(dark.len(), matrix.len(), "{name}");
                        if *dark != matrix {
                            changed.push(name.clone());
                            *dark = matrix.clone();
                        }
                    }
                }
            }
        }
        (scene, changed)
    }

    /// Every golden with a code on show: its codes, drawn from its scene
    /// over the page v5 prints without them, give the page v5 prints with
    /// them, once each unfitted QR code takes the `qrcode` crate's matrix.
    /// So the barcodes and the fitted QR codes print v5's dots, and the
    /// unfitted QR codes too but in the cells where the two matrices differ:
    /// those of `common`'s `qr-zone` and `elements`' `qr-l` and `qr-m`
    /// alone. Their dots change, as decision 3 (a) takes, and story E4-22
    /// writes their records again.
    #[test]
    fn every_corpus_code_prints_v5_s_dots_but_where_the_npm_matrix_differs() {
        let mut checked = Vec::new();
        let mut changed = Vec::new();
        let mut dots_changed = Vec::new();
        for named in goldens() {
            let document = &named.document;
            for page in &document.pages {
                let page = page.id.as_str();
                let profile = profile_for(document, page);
                let (npm_dots, scene, full) = differences(document, page, profile);
                let (v5_matrices, differ) = with_crate_matrices(&scene);
                let has_codes = scene.items.iter().any(|item| {
                    matches!(item, Item::Group(element) if element.items.iter().any(
                        |item| matches!(item, Item::Group(group) if group.code.is_some())
                    ))
                });
                if !has_codes {
                    continue;
                }
                let dots = compare(document, page, profile, &v5_matrices, &full);
                assert!(
                    dots.is_empty(),
                    "{} {page}: {} dots differ, first {:?}",
                    named.name,
                    dots.len(),
                    &dots[..dots.len().min(5)]
                );
                checked.push(named.name.clone());
                // The codes as the scene draws them, with the npm matrix.
                assert_eq!(
                    npm_dots.is_empty(),
                    differ.is_empty(),
                    "{} {page}: {} dots",
                    named.name,
                    npm_dots.len()
                );
                if !npm_dots.is_empty() {
                    dots_changed.push((named.name.clone(), npm_dots.len()));
                }
                changed.extend(
                    differ
                        .into_iter()
                        .map(|code| format!("{} {code}", named.name)),
                );
            }
        }
        assert_eq!(
            checked,
            [
                "atelier-products",
                "common",
                "elements",
                "example-label",
                "product-label",
                "template"
            ]
        );
        assert_eq!(
            changed,
            [
                "common common M",
                "elements https://makersbrain.com/l L",
                "elements https://makersbrain.com/m M"
            ]
        );
        // The grey dots that change, before the page is dithered.
        let dots_changed: Vec<(&str, usize)> = dots_changed
            .iter()
            .map(|(name, dots)| (name.as_str(), *dots))
            .collect();
        assert_eq!(dots_changed, [("common", 480), ("elements", 1628)]);
    }
}
