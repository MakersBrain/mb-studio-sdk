// SPDX-License-Identifier: AGPL-3.0-or-later
//! The text in the bitmap face of a scene drawn to dots (story E4-11), as
//! story E4-17's dots backend is to draw it, for the tests that hold it to
//! the dots v5 prints today.
//!
//! [`draw_text`] draws the text items of an unrotated scene on a page of
//! dots at the scene's dpi: each element's group opaque, then blended back
//! over what was below at its alpha as v5 blends an element (`v5/render.rs`,
//! `blend_back`); each [`BitmapText`] in its colour's Rec. 709 luma, rounded
//! down, as v5 prints a text's ink, setting the dots of each of its
//! [`rectangles`](BitmapText::rectangles), in order.

use mb_studio_render::scene::{BitmapText, Colour, Item, PageScene};

use super::codes::{Dots, dot};

/// The grey v5 prints a text's colour at: its Rec. 709 luma, rounded down.
pub fn grey(colour: &Colour) -> u8 {
    let [r, g, b, _] = colour.rgba.map(u32::from);
    ((2126 * r + 7152 * g + 722 * b) / 10_000) as u8
}

/// The bitmap texts of the scene's element groups, outside its codes, in
/// paint order, each with its element's index.
pub fn bitmap_texts(scene: &PageScene) -> Vec<(usize, &BitmapText)> {
    let mut texts = Vec::new();
    for item in &scene.items {
        let Item::Group(element) = item else { continue };
        for item in &element.items {
            if let Item::BitmapText(text) = item {
                texts.push((element.element.expect("an element's group"), text));
            }
        }
    }
    texts
}

/// Draws the scene's text over `page` (see the module documentation).
pub fn draw_text(scene: &PageScene, page: &mut Dots) {
    let dpi = scene.dpi.expect("a scene with a dpi");
    for item in &scene.items {
        let Item::Group(element) = item else {
            panic!("not an element's group: {item:?}");
        };
        let texts: Vec<&BitmapText> = element
            .items
            .iter()
            .filter_map(|item| match item {
                Item::BitmapText(text) => Some(text),
                _ => None,
            })
            .collect();
        if texts.is_empty() {
            continue;
        }
        assert!(element.transform.is_none(), "a turned text: {element:?}");
        let before = page.pixels.clone();
        let mut alpha = 1000;
        for text in texts {
            assert_eq!(dot(text.dot, dpi), 1);
            let level = grey(&text.colour);
            for rectangle in text.rectangles() {
                page.fill(
                    rectangle.x,
                    rectangle.y,
                    rectangle.x + rectangle.width,
                    rectangle.y + rectangle.height,
                    level,
                );
            }
            alpha = text.alpha;
        }
        if alpha < 1000 {
            // v5's `blend_back`.
            for (after, &under) in page.pixels.iter_mut().zip(&before) {
                if *after != under {
                    let delta = i32::from(*after) - i32::from(under);
                    *after = (i32::from(under)
                        + (delta * i32::from(alpha) + delta.signum() * 500) / 1000)
                        as u8;
                }
            }
        }
    }
}

/// The page v5 prints for a document's text, against its text drawn from
/// its scene.
#[cfg(feature = "v5")]
pub mod against_v5 {
    use mb_studio_render::model::StudioDocument;
    use mb_studio_render::scene::{PageScene, SceneOptions, build_page_partial_by_id};
    use serde_json::{Value, json};

    use super::draw_text;
    use crate::scene_support::codes::Dots;
    use crate::scene_support::codes::against_v5::v5_page;

    /// Whether every run of the story `id` is in the bitmap face.
    fn bitmap_story(value: &Value, id: &str) -> bool {
        let builtin = |font: &str| {
            value["fonts"].as_array().unwrap().iter().any(|candidate| {
                candidate["id"] == font && candidate["source"].get("builtin").is_some()
            })
        };
        let story = value["stories"]
            .as_array()
            .unwrap()
            .iter()
            .find(|story| story["id"] == id)
            .unwrap();
        let defaults = story["defaults"]["font"].as_str().unwrap();
        match story["runs"].as_array() {
            None => builtin(defaults),
            Some(runs) => runs
                .iter()
                .all(|run| builtin(run["font"].as_str().unwrap_or(defaults))),
        }
    }

    /// The document with every element hidden but its text in the bitmap
    /// face, and that text upright: what the scene's bitmap text alone is
    /// held to, as story E4-17's dots backend turns a turned element's
    /// group.
    pub fn text_only(document: &StudioDocument) -> StudioDocument {
        let mut value = serde_json::to_value(document).unwrap();
        let shown: Vec<Vec<bool>> = value["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|page| {
                page["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|element| match element["type"].as_str() {
                        Some("text") => {
                            element.get("path").is_none()
                                && bitmap_story(&value, element["story"].as_str().unwrap())
                        }
                        _ => false,
                    })
                    .collect()
            })
            .collect();
        for (page, shown) in value["pages"].as_array_mut().unwrap().iter_mut().zip(shown) {
            for (element, shown) in page["elements"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .zip(shown)
            {
                if shown {
                    element["transform"]["rotation"] = json!(0);
                } else if element["type"].as_str() != Some("group") {
                    element["visible"] = json!(false);
                }
            }
        }
        serde_json::from_value(value).unwrap()
    }

    /// The document with every text frame whose story has no line feed set
    /// to `overflow`, and every frame whose story without runs has one
    /// hidden: decision 21 of the E4 stories lays such a story out one
    /// paragraph per line feed (story E4-51), where v5 keeps a line feed on
    /// its line. A story with runs has one paragraph per line feed in v5
    /// too.
    #[allow(dead_code)]
    pub fn with_overflow(document: &StudioDocument, overflow: &str) -> StudioDocument {
        let mut value = serde_json::to_value(document).unwrap();
        let stories = value["stories"].clone();
        let story = |id: &str| {
            stories
                .as_array()
                .unwrap()
                .iter()
                .find(|story| story["id"] == id)
                .cloned()
                .unwrap()
        };
        for page in value["pages"].as_array_mut().unwrap() {
            for element in page["elements"].as_array_mut().unwrap() {
                if element["type"].as_str() != Some("text") {
                    continue;
                }
                let story = story(element["story"].as_str().unwrap());
                let feed = story["text"].as_str().unwrap().contains('\n');
                let runs = story["runs"]
                    .as_array()
                    .is_some_and(|runs| !runs.is_empty());
                if !feed {
                    element["overflow"] = json!(overflow);
                } else if !runs {
                    element["visible"] = json!(false);
                }
            }
        }
        serde_json::from_value(value).unwrap()
    }

    /// The document with every element hidden.
    pub fn blank(document: &StudioDocument) -> StudioDocument {
        let mut value = serde_json::to_value(document).unwrap();
        for page in value["pages"].as_array_mut().unwrap() {
            for element in page["elements"].as_array_mut().unwrap() {
                if element["type"].as_str() != Some("group") {
                    element["visible"] = json!(false);
                }
            }
        }
        serde_json::from_value(value).unwrap()
    }

    /// The dots, as column and row, where the page's text, drawn from the
    /// scene of [`text_only`] over the blank page v5 prints, differs from the
    /// page v5 prints for [`text_only`]; with that scene and the dots v5
    /// prints black, so that a test can tell the page had text.
    pub fn differences(
        document: &StudioDocument,
        page: &str,
        profile: &str,
    ) -> (Vec<(u32, u32)>, PageScene, usize) {
        let document = text_only(document);
        let full = v5_page(&document, page, profile);
        let base = v5_page(&blank(&document), page, profile);
        assert_eq!((base.width, base.height), (full.width, full.height));
        let (scene, pending) =
            build_page_partial_by_id(&document, page, profile, &SceneOptions::default()).unwrap();
        assert!(pending.is_empty(), "{page}: {pending:?}");
        let mut drawn = Dots {
            width: base.width,
            height: base.height,
            pixels: base.pixels.clone(),
        };
        draw_text(&scene, &mut drawn);
        let differ = (0..full.height)
            .flat_map(|y| (0..full.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let at = (y * full.width + x) as usize;
                drawn.pixels[at] != full.pixels[at]
            })
            .collect();
        let inked = full
            .pixels
            .iter()
            .zip(&base.pixels)
            .filter(|(full, base)| full != base)
            .count();
        (differ, scene, inked)
    }
}
