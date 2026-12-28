// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-04 on the corpus: every page of the 18 converted goldens builds
//! the scene that `fixtures/scene/corpus/` holds, and in the `groups` golden
//! each child's alpha is its own opacity times its groups'. Story E4-07: the
//! `image-crop-small` and `images` goldens hold their crops exactly and their
//! `cover` fit, and the placed SVGs of `common` and `elements` are vectors.
//!
//! The goldens are read from `tools/convert-v5/fixtures/expected/`, through
//! [`corpus`] alone, so that E3-46's move to `fixtures/v6/corpus/` changes
//! one path. The crate archive does not hold that folder, so it leaves this
//! test out (`Cargo.toml`, `exclude`).
#![cfg(all(feature = "model", feature = "v5"))]

mod scene_support;

use std::path::PathBuf;

use mb_studio_render::scene::{
    Fit, Geometry, Group, Image, Item, PageScene, PixelSize, Rect, SceneOptions,
    build_page_partial_by_id,
};
use serde_json::Value;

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
