// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-04 on the corpus: every page of the 18 converted goldens builds
//! the scene that `fixtures/scene/corpus/` holds, and in the `groups` golden
//! each child's alpha is its own opacity times its groups'. Story E4-07: the
//! `image-crop-small` and `images` goldens hold their crops exactly and their
//! `cover` fit, and the placed SVGs of `common` and `elements` are vectors.
//! Story E4-08 on it: every QR code the goldens draw has the npm package's
//! matrix, and every code prints the dots v5 prints, but for the cells where
//! an unfitted QR code's npm matrix is not the `qrcode` crate's.
//!
//! The goldens are read from `tools/convert-v5/fixtures/expected/`, through
//! `tests/support/corpus.rs`, as every test of this crate reads them, so that
//! E3-46's move to `fixtures/v6/corpus/` changes one path. The crate archive
//! does not hold that folder, so it leaves this test out (`Cargo.toml`,
//! `exclude`).
#![cfg(all(feature = "model", feature = "v5"))]

#[path = "support/corpus.rs"]
mod corpus;
mod scene_support;

use mb_studio_render::scene::{
    Fit, Geometry, Group, Image, Item, PageScene, PixelSize, Rect, SceneOptions,
    build_page_partial_by_id,
};
use serde_json::Value;

use scene_support::codes::{matrix_hash, qr_codes};
use scene_support::{Named, check_set, fixture, read_documents};

fn goldens() -> Vec<Named> {
    let documents = read_documents(&corpus::goldens(), ".mbs.json");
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
            let alpha = match item {
                Item::Shape(shape) => shape.alpha,
                Item::BitmapText(text) => text.alpha,
                _ => panic!("neither a shape nor bitmap text: {item:?}"),
            };
            alphas.push((id(group), alpha));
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
            // 1000 x 500 / 1000 = 500, then 500 x 800 / 1000 (story E4-11).
            ("inner-text", 400),
            ("first", 1000),
            ("between", 1000),
            ("last", 1000),
            ("locked-child", 1000),
            ("locked-locked", 1000),
            // `zone-inherits` and `zone-own` lie in the zones below the
            // page, whose cells cannot show on it: their groups hold none,
            // as v5 draws nothing off its canvas (story E4-11).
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
    // The texts, all in the bitmap face, are drawn (story E4-11).
    assert!(pending.is_empty(), "{pending:?}");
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

fn golden(name: &str) -> Named {
    goldens()
        .into_iter()
        .find(|named| named.name == name)
        .unwrap()
}

/// The images of a page's scene, by the element whose group holds each.
fn images(scene: &PageScene) -> Vec<(usize, &Image)> {
    let mut images = Vec::new();
    for item in &scene.items {
        let Item::Group(group) = item else {
            panic!("not an element's group: {item:?}");
        };
        for item in &group.items {
            if let Item::Image(image) = item {
                images.push((group.element.unwrap(), image));
            }
        }
    }
    images
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// `image-crop-small`: a 40 by 30 pixel image cropped to its middle quarter,
/// from 250 permille across and down, 500 wide and high, contained in an
/// 18 by 12 mm box. The crop starts 7.5 pixels down, which the projection
/// rounds to 8 (`project.rs`, `crop_axis`); the scene keeps the half pixel,
/// and contains the 20 by 15 pixel source, 4:3, in the 3:2 box.
#[test]
fn the_image_crop_small_golden_holds_its_crop_exactly() {
    let named = golden("image-crop-small");
    let page = &fixture(&named).pages[0];
    let images = images(&page.scene);
    let [(_, image)] = images.as_slice() else {
        panic!("one image: {images:?}");
    };
    assert_eq!(
        image.pixels,
        PixelSize {
            width: 40,
            height: 30
        }
    );
    assert_eq!(image.source, rect(10.0, 7.5, 20.0, 15.0));
    assert_eq!(image.bounds, rect(2000.0, 2000.0, 18000.0, 12000.0));
    assert_eq!(image.fit, Fit::Contain);
    assert_eq!(image.target, rect(3000.0, 2000.0, 16000.0, 12000.0));
}

/// `images`: a 40 by 30 pixel image contained in one 18 by 12 mm box and
/// covering another, which the projection draws as a stretch; a 1000 by 8
/// pixel strip cropped across from 200 to 700 permille, exactly 200 to 700
/// pixels.
#[test]
fn the_images_golden_holds_its_cover_fit_and_its_crops() {
    let named = golden("images");
    let page = &fixture(&named).pages[0];
    let images = images(&page.scene);
    let image = |element: usize| {
        images
            .iter()
            .find(|(index, _)| *index == element)
            .map(|(_, image)| *image)
            .unwrap()
    };
    let contained = image(0);
    assert_eq!(contained.fit, Fit::Contain);
    assert_eq!(contained.source, rect(0.0, 0.0, 40.0, 30.0));
    assert_eq!(contained.target, rect(3000.0, 2000.0, 16000.0, 12000.0));
    let covered = image(1);
    assert_eq!(covered.fit, Fit::Cover);
    assert_eq!(covered.bounds, rect(22000.0, 2000.0, 18000.0, 12000.0));
    assert_eq!(covered.source, rect(0.0, 0.0, 40.0, 30.0));
    // The box's width, and the 4:3 height that covers its 12 mm, centred.
    assert_eq!(covered.target, rect(22000.0, 1250.0, 18000.0, 13500.0));
    let strip = image(3);
    assert_eq!(
        strip.pixels,
        PixelSize {
            width: 1000,
            height: 8
        }
    );
    assert_eq!(strip.source, rect(200.0, 0.0, 500.0, 8.0));
    // Every source within its image, and every target a fit of it.
    for (_, image) in &images {
        let pixels = image.pixels;
        assert!(image.source.x >= 0.0 && image.source.y >= 0.0);
        assert!(image.source.x + image.source.width <= f64::from(pixels.width));
        assert!(image.source.y + image.source.height <= f64::from(pixels.height));
    }
}

/// The placed SVGs of `common` and `elements` become vector shapes, inside
/// a group clipped to where each lands in its box, and never an image.
#[test]
fn the_placed_svgs_of_the_corpus_are_vectors() {
    for name in ["common", "elements"] {
        let named = golden(name);
        let page_elements = &named.document.pages[0].elements;
        let svgs: Vec<usize> = page_elements
            .iter()
            .enumerate()
            .filter(|(_, element)| serde_json::to_value(element).unwrap()["type"] == "svg")
            .map(|(index, _)| index)
            .collect();
        assert!(!svgs.is_empty(), "{name}");
        let page = &fixture(&named).pages[0];
        assert!(
            page.pending
                .iter()
                .all(|pending| !svgs.contains(&pending.element))
        );
        for item in &page.scene.items {
            let Item::Group(group) = item else {
                panic!("not an element's group: {item:?}");
            };
            if !svgs.contains(&group.element.unwrap()) {
                continue;
            }
            assert!(group.clip.is_some(), "{name}");
            assert!(!group.items.is_empty(), "{name}");
            for item in &group.items {
                let Item::Shape(shape) = item else {
                    panic!("{name}: an SVG drew {item:?}");
                };
                assert!(matches!(shape.geometry, Geometry::Path { .. }));
            }
        }
        assert!(page.scene.embedded.is_empty() && page.scene.left_out.is_empty());
    }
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
    use crate::scene_support::text;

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

    /// Decision 21's criterion for story E4-51: every frame in the bitmap
    /// face whose text has no line feed gives the items story E4-11 gives
    /// it, the dots v5 prints, in every overflow mode. Each golden's text in
    /// the face is drawn as above with every such frame set to each mode;
    /// a story without runs that has a line feed, which decision 21 lays out
    /// one paragraph per line feed, is hidden.
    #[test]
    fn every_corpus_text_without_a_line_feed_prints_v5_s_dots_in_every_overflow_mode() {
        let mut checked = 0;
        for named in goldens() {
            for overflow in [
                "no-wrap",
                "word-wrap",
                "clip",
                "shrink-to-fit",
                "auto-height",
            ] {
                let document = text::against_v5::with_overflow(&named.document, overflow);
                for page in &document.pages {
                    let page = page.id.as_str();
                    let profile = profile_for(&document, page);
                    let (dots, scene, _) = text::against_v5::differences(&document, page, profile);
                    if text::bitmap_texts(&scene).is_empty() {
                        continue;
                    }
                    assert!(
                        dots.is_empty(),
                        "{} {page} {overflow}: {} dots differ, first {:?}",
                        named.name,
                        dots.len(),
                        &dots[..dots.len().min(5)]
                    );
                    checked += 1;
                }
            }
        }
        // The 14 goldens of the test above, in each of the 5 modes.
        assert_eq!(checked, 14 * 5);
    }

    /// Story E4-11: the text of every golden in the bitmap face, upright and
    /// alone on its page, drawn from its scene over the blank page v5
    /// prints, gives the dots v5 prints for it, in its greys, at its
    /// opacity, clipped to its box: every golden with such text, the bitmap
    /// stories of `text` among them (its stories in an outline face, or
    /// mixing faces, hidden). `resources` has none: its one story mixes the
    /// faces. Story E4-17's dots backend turns a turned text's group as it
    /// turns any other.
    #[test]
    fn every_corpus_text_in_the_bitmap_face_prints_v5_s_dots() {
        let mut checked = Vec::new();
        for named in goldens() {
            let document = &named.document;
            for page in &document.pages {
                let page = page.id.as_str();
                let profile = profile_for(document, page);
                let (dots, scene, inked) = text::against_v5::differences(document, page, profile);
                if text::bitmap_texts(&scene).is_empty() {
                    assert_eq!(inked, 0, "{} {page}", named.name);
                    continue;
                }
                assert!(inked > 0, "{} {page}", named.name);
                assert!(
                    dots.is_empty(),
                    "{} {page}: {} dots differ, first {:?}",
                    named.name,
                    dots.len(),
                    &dots[..dots.len().min(5)]
                );
                checked.push(named.name.clone());
            }
        }
        assert_eq!(
            checked,
            [
                "atelier-products",
                "colours",
                "common",
                "elements",
                "example-label",
                "groups",
                "media-continuous-fit",
                "media-continuous-fixed",
                "media-rectangle",
                "media-round",
                "product-label",
                "sdk-v5-text",
                "template",
                "text",
            ]
        );
    }
}
