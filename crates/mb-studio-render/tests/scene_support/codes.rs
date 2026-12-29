// SPDX-License-Identifier: AGPL-3.0-or-later
//! The barcodes and QR codes of a scene drawn to dots (story E4-08), as
//! story E4-17's dots backend is to draw them, for the tests that hold them
//! to the dots v5 prints today and to the npm package's QR matrices.
//!
//! [`code_dots`] draws the code groups of an unrotated scene on a page of
//! white dots at the scene's dpi: each element's group opaque, then blended
//! back over what was below at its alpha as v5 blends an element
//! (`v5/render.rs`, `blend_back`); each item of a code solid, black for a
//! colour whose Rec. 709 luma is below 128 and white for any other (v5's
//! `Ink::machine_readable`); each dark cell of a module grid filling the
//! dots between its edges, each lit bit of a bitmap cell its dot, and a
//! rectangular path the dots between its edges. Every edge must lie on a
//! whole dot.

use mb_studio_render::scene::{Code, Colour, Geometry, Group, Item, PageScene, PathCommand, Shape};
use sha2::{Digest, Sha256};

/// The dot of an edge `micrometres` from the page's corner at `dpi`, which
/// must lie within a thousandth of a dot of a whole dot.
pub fn dot(micrometres: f64, dpi: u16) -> i64 {
    let dots = micrometres * f64::from(dpi) / 25_400.0;
    let whole = dots.round();
    assert!(
        (dots - whole).abs() < 1e-3,
        "{micrometres} µm is not on a dot at {dpi} dpi"
    );
    whole as i64
}

/// The grey a code's colour prints at: v5's `Ink::machine_readable`.
pub fn solid(colour: &Colour) -> u8 {
    let [r, g, b, _] = colour.rgba.map(u32::from);
    if (2126 * r + 7152 * g + 722 * b) / 10_000 < 128 {
        0
    } else {
        255
    }
}

/// A page of dots, row by row.
pub struct Dots {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Dots {
    pub fn white(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![255; (width * height) as usize],
        }
    }

    pub fn set(&mut self, x: i64, y: i64, level: u8) {
        if x >= 0 && y >= 0 && x < i64::from(self.width) && y < i64::from(self.height) {
            self.pixels[(y as u32 * self.width + x as u32) as usize] = level;
        }
    }

    pub fn fill(&mut self, left: i64, top: i64, right: i64, bottom: i64, level: u8) {
        for y in top..bottom {
            for x in left..right {
                self.set(x, y, level);
            }
        }
    }
}

/// The code groups of an element's group, which must be unrotated when it
/// has one.
pub fn code_groups(element: &Group) -> Vec<&Group> {
    let codes: Vec<&Group> = element
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Group(group) if group.code.is_some() => Some(group),
            _ => None,
        })
        .collect();
    assert!(
        codes.is_empty() || element.transform.is_none(),
        "a turned code: {element:?}"
    );
    codes
}

/// Draws the scene's codes over `page` (see the module documentation).
pub fn draw_codes(scene: &PageScene, page: &mut Dots) {
    let dpi = scene.dpi.expect("a scene with a dpi");
    for item in &scene.items {
        let Item::Group(element) = item else {
            panic!("not an element's group: {item:?}");
        };
        let before = page.pixels.clone();
        let mut alpha = 1000;
        for code in code_groups(element) {
            for item in &code.items {
                alpha = draw_item(item, dpi, page);
            }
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

/// Draws one item of a code, and returns its alpha.
fn draw_item(item: &Item, dpi: u16, page: &mut Dots) -> u16 {
    match item {
        Item::Shape(Shape {
            geometry,
            fill: Some(mb_studio_render::scene::Paint::Solid { colour }),
            stroke: None,
            alpha,
            ..
        }) => {
            let level = solid(colour);
            match geometry {
                Geometry::Modules {
                    columns,
                    rows,
                    dark,
                } => {
                    assert_eq!(dark.len() + 1, rows.len());
                    for (row, cells) in dark.iter().enumerate() {
                        assert_eq!(cells.len() + 1, columns.len());
                        for (column, cell) in cells.chars().enumerate() {
                            if cell == '1' {
                                page.fill(
                                    dot(columns[column], dpi),
                                    dot(rows[row], dpi),
                                    dot(columns[column + 1], dpi),
                                    dot(rows[row + 1], dpi),
                                    level,
                                );
                            } else {
                                assert_eq!(cell, '0');
                            }
                        }
                    }
                }
                Geometry::Path { commands, .. } => {
                    let [
                        PathCommand::MoveTo(a),
                        PathCommand::LineTo(b),
                        PathCommand::LineTo(c),
                        PathCommand::LineTo(d),
                        PathCommand::Close,
                    ] = commands.as_slice()
                    else {
                        panic!("not a rectangle: {commands:?}");
                    };
                    assert!(a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x);
                    page.fill(
                        dot(a.x, dpi),
                        dot(a.y, dpi),
                        dot(c.x, dpi),
                        dot(c.y, dpi),
                        level,
                    );
                }
                other => panic!("not a code's geometry: {other:?}"),
            }
            *alpha
        }
        Item::BitmapText(text) => {
            assert_eq!(dot(text.dot, dpi), 1);
            let level = solid(&text.colour);
            let scale = i64::from(text.scale);
            for cell in &text.cells {
                for (row, bits) in (0_i64..).zip(cell.rows) {
                    for column in 0..8_i64 {
                        if bits & (1 << column) != 0 {
                            let x = cell.x + column * scale;
                            let y = cell.y + row * scale;
                            page.fill(x, y, x + scale, y + scale, level);
                        }
                    }
                }
            }
            text.alpha
        }
        other => panic!("not a code's item: {other:?}"),
    }
}

/// The QR codes of a scene: each code's data, level and its module grid's
/// rows, `1` for dark.
pub fn qr_codes(scene: &PageScene) -> Vec<(String, String, Vec<String>)> {
    let mut codes = Vec::new();
    for item in &scene.items {
        let Item::Group(element) = item else { continue };
        for item in &element.items {
            let Item::Group(group) = item else { continue };
            let Some(Code::Qr {
                data,
                error_correction,
                ..
            }) = &group.code
            else {
                continue;
            };
            let grids: Vec<&Vec<String>> = group
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Shape(Shape {
                        geometry: Geometry::Modules { dark, .. },
                        ..
                    }) => Some(dark),
                    _ => None,
                })
                .collect();
            let [dark] = grids.as_slice() else {
                panic!("a QR code without one module grid: {group:?}");
            };
            codes.push((
                data.clone(),
                format!("{error_correction:?}"),
                (*dark).clone(),
            ));
        }
    }
    codes
}

/// The SHA-256 of a matrix's rows, joined, as `fixtures/qr/npm-qrcode.json`
/// gives it.
pub fn matrix_hash(rows: &[String]) -> String {
    format!("{:x}", Sha256::digest(rows.concat().as_bytes()))
}

/// The page v5 prints, with the page's codes and without them, for the
/// tests that hold a scene's codes to it.
#[cfg(feature = "v5")]
pub mod against_v5 {
    use mb_studio_render::model::StudioDocument;
    use mb_studio_render::project::{ProjectOptions, project_page};
    use mb_studio_render::scene::{PageScene, SceneOptions, build_page_partial_by_id};
    use mb_studio_render::v5::limits::ProcessingLimits;
    use mb_studio_render::v5::raster::GrayRaster;
    use mb_studio_render::v5::render;
    use serde_json::json;

    use super::{Dots, draw_codes};

    /// The grey page v5 prints for the page through the profile today: the
    /// projection in the form the editor prints, rendered before dithering.
    pub fn v5_page(document: &StudioDocument, page: &str, profile: &str) -> GrayRaster {
        let options = ProjectOptions {
            thermal: true,
            ..ProjectOptions::default()
        };
        let projected = project_page(document, page, profile, &options).unwrap();
        render::render_gray_with_limits(
            &projected,
            render::options_for_document(&projected),
            &ProcessingLimits::default(),
        )
        .unwrap()
    }

    /// The document with every barcode and QR code hidden.
    pub fn without_codes(document: &StudioDocument) -> StudioDocument {
        let mut value = serde_json::to_value(document).unwrap();
        for page in value["pages"].as_array_mut().unwrap() {
            for element in page["elements"].as_array_mut().unwrap() {
                if matches!(element["type"].as_str(), Some("barcode" | "qr-code")) {
                    element["visible"] = json!(false);
                }
            }
        }
        serde_json::from_value(value).unwrap()
    }

    /// The dots, as column and row, where the page's codes, drawn from its
    /// scene over the page v5 prints without them, differ from the page v5
    /// prints with them; with the scene, and the page v5 prints.
    pub fn differences(
        document: &StudioDocument,
        page: &str,
        profile: &str,
    ) -> (Vec<(u32, u32)>, PageScene, GrayRaster) {
        let full = v5_page(document, page, profile);
        let (scene, _) =
            build_page_partial_by_id(document, page, profile, &SceneOptions::default()).unwrap();
        let differ = compare(document, page, profile, &scene, &full);
        (differ, scene, full)
    }

    /// The dots, as column and row, where the codes of `scene`, drawn over
    /// the page v5 prints without the page's codes, differ from `full`.
    pub fn compare(
        document: &StudioDocument,
        page: &str,
        profile: &str,
        scene: &PageScene,
        full: &GrayRaster,
    ) -> Vec<(u32, u32)> {
        let base = v5_page(&without_codes(document), page, profile);
        assert_eq!((base.width, base.height), (full.width, full.height));
        let mut drawn = Dots {
            width: base.width,
            height: base.height,
            pixels: base.pixels,
        };
        draw_codes(scene, &mut drawn);
        (0..full.height)
            .flat_map(|y| (0..full.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let at = (y * full.width + x) as usize;
                drawn.pixels[at] != full.pixels[at]
            })
            .collect()
    }
}
