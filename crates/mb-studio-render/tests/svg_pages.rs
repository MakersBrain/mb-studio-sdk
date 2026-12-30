// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-29: SVG pages from page scenes (`backend::svg`).
//!
//! - Every page of the 18 converted goldens and of `fixtures/v6/valid`, each
//!   through its profile, and both pages of the shape sampler, `paints`
//!   among them, writes an SVG that resvg draws at 4 pixels a millimetre as
//!   poppler draws the PDF backend's page of the same scene, within the
//!   tolerance of [`compare::Comparison`], E4-23's. The PDF backend stands
//!   in for story E4-18's render, which does not exist yet: its code shares
//!   nothing with this backend's, and poppler nothing with resvg. Every
//!   gradient of those SVGs is in `userSpaceOnUse` units, at the scene's
//!   points.
//! - The SVG of a page with a QR code and a barcode gives back both, with
//!   their data, when today's reader (`svg_pages/reader.rs`) reads each
//!   code's group; a page of one code it reads whole.
//! - No SVG of those pages, nor of pages written to attack the backend,
//!   holds a script, a reference outside the file or a placed SVG's markup
//!   (`svg_pages/safety.rs`).
//! - A translucent shape's outline does not darken its fill; a placed SVG's
//!   own opacity is a `<g opacity>`.
//! - The same scene gives the same bytes, each page's ids are its own, and
//!   a page whose resources cannot be read is refused.
//! - A frame that mixes the bitmap face with an outline face (story E4-51)
//!   writes its cells' dots and its outline text, and nothing unsafe.
//! - Where Inkscape is on `PATH`, it draws the pages as poppler draws the
//!   PDF backend's (`svg_pages/inkscape.rs`, skipped without it unless
//!   `MB_STUDIO_REQUIRE_INKSCAPE` is set; CI does not run it). Inkscape 1.4
//!   does not clip a nested `<svg>` viewport to itself, so each image's
//!   viewport sits in a group clipped to its box: resvg, librsvg and
//!   poppler's render of the PDF clip either way, and only a render in
//!   Inkscape shows the difference (the review of story E4-29).
//!
//! The PDF tools come from `PATH` (`tests/pdf_support`). The crate archive,
//! which cannot build `pdf` nor `text-layout`, leaves this file and
//! `tests/svg_pages/` out.
#![cfg(all(
    feature = "model",
    feature = "v5",
    feature = "pdf",
    feature = "text-layout"
))]

#[path = "svg_pages/compare.rs"]
mod compare;
#[path = "support/corpus.rs"]
mod corpus;
#[path = "svg_pages/inkscape.rs"]
mod inkscape;
#[allow(dead_code)]
mod pdf_support;
#[path = "svg_pages/reader.rs"]
mod reader;
#[path = "svg_pages/safety.rs"]
mod safety;
mod scene_support;

use std::cell::RefCell;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use mb_studio_render::backend::pdf::{PdfOptions, PdfSources, write_pdf};
use mb_studio_render::backend::svg::{SvgErrorCode, SvgSources, write_svg};
use mb_studio_render::layout::TextEngine;
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{
    Item, PageScene, Paint, SceneErrorCode, SceneOptions, build_page_by_id,
    build_page_partial_by_id,
};
use mb_studio_render::store::sha256_hex;
use resvg::tiny_skia::{self, Pixmap};
use resvg::usvg::{self, roxmltree};
use serde_json::{Value, json};

use compare::Comparison;
use pdf_support::{PdfTools, Tool};
use scene_support::{Named, profile_for, read_document, read_documents};

/// Pixels per micrometre of the renders the criteria compare: 4 a
/// millimetre.
const SCALE: f64 = 0.004;

/// The shape sampler, whose second page is `paints`.
const SAMPLER: &str = "fixtures/v6/sampler/shape-sampler.mbs.json";

/// The 18 converted goldens, the documents of `fixtures/v6/valid`, and the
/// shape sampler.
fn documents() -> Vec<Named> {
    let mut documents = read_documents(&corpus::goldens(), ".mbs.json");
    assert_eq!(documents.len(), 18);
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    documents.extend(read_documents(&root.join("fixtures/v6/valid"), ".json"));
    documents.push(Named {
        name: "shape-sampler".to_owned(),
        document: read_document(&root.join(SAMPLER)),
    });
    documents
}

/// The scene of every page of `document`, each through its profile, laid
/// out with `engine`; what is pending is left out of the scene, as
/// `build_page_partial` leaves it.
fn scenes(document: &StudioDocument, engine: &RefCell<TextEngine>) -> Vec<PageScene> {
    let options = SceneOptions {
        text: Some(engine),
        ..SceneOptions::default()
    };
    document
        .pages
        .iter()
        .map(|page| {
            let id = page.id.as_str();
            build_page_partial_by_id(document, id, profile_for(document, id), &options)
                .unwrap_or_else(|error| panic!("{id}: {error}"))
                .0
        })
        .collect()
}

/// The size in pixels of a render of the scene's bleed box at [`SCALE`].
fn pixels(scene: &PageScene) -> (u32, u32) {
    let bleed = scene.bleed_box();
    (
        (bleed.width * SCALE).round() as u32,
        (bleed.height * SCALE).round() as u32,
    )
}

/// Writes `bytes` to `name` in the test's scratch folder.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// resvg's render of `svg` `width` by `height` pixels, over white.
fn render(svg: &str, width: u32, height: u32) -> Pixmap {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
    let mut pixmap = Pixmap::new(width, height).unwrap();
    pixmap.fill(tiny_skia::Color::WHITE);
    let size = tree.size();
    let transform = tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
}

/// A gradient as the criteria compare it: its kind and its numbers in
/// millimetres, as SVG writes them.
#[derive(Debug, Clone, PartialEq)]
struct Gradient {
    kind: &'static str,
    numbers: Vec<f64>,
}

impl Gradient {
    fn close(&self, other: &Gradient) -> bool {
        self.kind == other.kind
            && self.numbers.len() == other.numbers.len()
            && self
                .numbers
                .iter()
                .zip(&other.numbers)
                .all(|(a, b)| (a - b).abs() <= 1e-6)
    }
}

/// Every gradient the scene paints with that SVG would draw as a gradient,
/// at its points in millimetres: a linear one's start and end, a circular
/// one's centre, radius and focus, and any other radial one's ellipse, as
/// the map of the unit circle and the focus in it.
fn scene_gradients(scene: &PageScene) -> Vec<Gradient> {
    fn paint(paint: &Paint, out: &mut Vec<Gradient>) {
        let mm = |micrometres: f64| micrometres / 1000.0;
        match paint {
            Paint::Axial {
                start, end, stops, ..
            } if stops.len() > 1 && start != end => out.push(Gradient {
                kind: "linearGradient",
                numbers: vec![mm(start.x), mm(start.y), mm(end.x), mm(end.y)],
            }),
            Paint::Elliptical {
                centre,
                radius_x,
                radius_y,
                focus,
                stops,
                ..
            } if stops.len() > 1 => {
                let determinant = radius_x.x * radius_y.y - radius_y.x * radius_x.y;
                if determinant == 0.0 {
                    return;
                }
                let length = |p: &mb_studio_render::scene::Point| p.x.hypot(p.y);
                let dot = radius_x.x * radius_y.x + radius_x.y * radius_y.y;
                if (length(radius_x) - length(radius_y)).abs() <= 1e-6 && dot.abs() <= 1e-6 {
                    out.push(Gradient {
                        kind: "radialGradient",
                        numbers: vec![
                            mm(centre.x),
                            mm(centre.y),
                            mm(length(radius_x)),
                            mm(focus.x),
                            mm(focus.y),
                        ],
                    });
                } else {
                    let (dx, dy) = (focus.x - centre.x, focus.y - centre.y);
                    out.push(Gradient {
                        kind: "radialGradient",
                        numbers: vec![
                            0.0,
                            0.0,
                            1.0,
                            (radius_y.y * dx - radius_y.x * dy) / determinant,
                            (radius_x.x * dy - radius_x.y * dx) / determinant,
                            mm(radius_x.x),
                            mm(radius_x.y),
                            mm(radius_y.x),
                            mm(radius_y.y),
                            mm(centre.x),
                            mm(centre.y),
                        ],
                    });
                }
            }
            _ => {}
        }
    }
    fn walk(items: &[Item], out: &mut Vec<Gradient>) {
        for item in items {
            match item {
                Item::Shape(shape) => {
                    if let Some(fill) = &shape.fill {
                        paint(fill, out);
                    }
                    if let Some(stroke) = &shape.stroke {
                        paint(&stroke.paint, out);
                    }
                }
                Item::Group(group) => walk(&group.items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let Some(background) = &scene.background {
        paint(background, &mut out);
    }
    walk(&scene.items, &mut out);
    out
}

/// Every gradient of the SVG `svg`, as [`scene_gradients`] gives the
/// scene's; panics where one is not in `userSpaceOnUse` units.
fn svg_gradients(svg: &str) -> Vec<Gradient> {
    let document = roxmltree::Document::parse(svg).unwrap();
    let number = |node: roxmltree::Node<'_, '_>, name: &str, default: Option<f64>| -> f64 {
        node.attribute(name)
            .map(|value| value.parse().unwrap())
            .or(default)
            .unwrap_or_else(|| panic!("{node:?} has no {name}"))
    };
    document
        .descendants()
        .filter_map(|node| {
            let kind = match node.tag_name().name() {
                "linearGradient" => "linearGradient",
                "radialGradient" => "radialGradient",
                _ => return None,
            };
            assert_eq!(
                node.attribute("gradientUnits"),
                Some("userSpaceOnUse"),
                "{node:?}"
            );
            let numbers = if kind == "linearGradient" {
                ["x1", "y1", "x2", "y2"]
                    .iter()
                    .map(|name| number(node, name, None))
                    .collect()
            } else {
                let (cx, cy) = (number(node, "cx", None), number(node, "cy", None));
                let mut numbers = vec![
                    cx,
                    cy,
                    number(node, "r", None),
                    number(node, "fx", Some(cx)),
                    number(node, "fy", Some(cy)),
                ];
                if let Some(matrix) = node.attribute("gradientTransform") {
                    let inside = matrix
                        .strip_prefix("matrix(")
                        .and_then(|rest| rest.strip_suffix(')'))
                        .unwrap();
                    numbers.extend(inside.split(' ').map(|value| value.parse::<f64>().unwrap()));
                }
                numbers
            };
            Some(Gradient { kind, numbers })
        })
        .collect()
}

/// Acceptance criteria 1 and 3 on the corpus: every page of the goldens,
/// of `fixtures/v6/valid` and of the shape sampler writes an SVG that holds
/// nothing [`safety::check`] refuses, whose gradients are the scene's in
/// `userSpaceOnUse` units, and that resvg draws as poppler draws the PDF
/// backend's page. The goldens' faces come from the text engine that laid
/// them out, the other documents' from their own resources.
#[test]
fn every_corpus_page_draws_as_the_pdf_backend_s_page_and_holds_nothing_unsafe() {
    let test = "every_corpus_page_draws_as_the_pdf_backend_s_page_and_holds_nothing_unsafe";
    let tools = PdfTools::find(test, &[Tool::Pdftoppm]);
    let folder = pdf_support::scratch(test);
    let mut failures = Vec::new();
    let mut pages = 0;
    let mut gradients = 0;
    for (index, named) in documents().into_iter().enumerate() {
        let document = &named.document;
        let engine = RefCell::new(TextEngine::new());
        let scenes = scenes(document, &engine);
        let engine = engine.borrow();
        let mut sources = SvgSources::new(document);
        let mut pdf_sources = PdfSources::new(document);
        if index < 18 {
            sources.text = Some(&engine);
            pdf_sources.text = Some(&engine);
        }
        let pdf = tools.as_ref().map(|_| {
            let bytes = write_pdf(&scenes, &pdf_sources, &PdfOptions::default())
                .unwrap_or_else(|error| panic!("{}: {error}", named.name))
                .bytes;
            write(&folder, &format!("{}.pdf", named.name), &bytes)
        });
        for (page, scene) in scenes.iter().enumerate() {
            let name = format!("{}-{page}", named.name);
            let svg = write_svg(scene, &sources).unwrap_or_else(|error| panic!("{name}: {error}"));
            write(&folder, &format!("{name}.svg"), svg.as_bytes());
            if let Err(why) = safety::check(&svg) {
                failures.push(format!("{name}: {why}"));
            }
            let expected = scene_gradients(scene);
            let found = svg_gradients(&svg);
            for gradient in &found {
                if !expected.iter().any(|scene| scene.close(gradient)) {
                    failures.push(format!("{name}: {gradient:?} is no gradient of the scene"));
                }
            }
            for gradient in &expected {
                if !found.iter().any(|svg| svg.close(gradient)) {
                    failures.push(format!(
                        "{name}: the scene's {gradient:?} is not in the SVG"
                    ));
                }
            }
            gradients += found.len();
            if let (Some(tools), Some(pdf)) = (&tools, &pdf) {
                let (width, height) = pixels(scene);
                let poppler = tools.render_rgb_sized(pdf, page as u32 + 1, width, height);
                let resvg = render(&svg, width, height);
                let comparison = Comparison::of(&poppler, &resvg);
                if !comparison.within_tolerance() {
                    resvg
                        .save_png(folder.join(format!("{name}-resvg.png")))
                        .unwrap();
                    failures.push(format!("{name}: {comparison:?}"));
                }
            }
            pages += 1;
        }
    }
    assert_eq!(
        pages, 27,
        "the corpus's 18 pages, the valid documents' 7 and the sampler's 2"
    );
    assert!(gradients > 0);
    assert!(
        failures.is_empty(),
        "(SVGs and renders in {}): {failures:#?}",
        folder.display()
    );
}

/// A design tool draws the SVGs as poppler draws the PDF backend's pages:
/// Inkscape, where it is on `PATH` ([`inkscape`]), draws every corpus page
/// and the hand-written page within [`Comparison`]'s tolerance, the images
/// among them clipped to their boxes. Inkscape 1.4 does not clip a nested
/// viewport to itself, which the group clipped to each image's box makes
/// up for. The sampler's `paints` page is left out: Inkscape 1.4.4 fills
/// the corner where its dashed square's outline begins and ends, which
/// poppler and resvg leave empty, as the dash pattern there is a gap.
#[test]
fn inkscape_draws_the_pages_as_poppler_draws_the_pdf() {
    let test = "inkscape_draws_the_pages_as_poppler_draws_the_pdf";
    let Some(inkscape) = inkscape::Inkscape::find(test) else {
        return;
    };
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let folder = pdf_support::scratch(test);
    let mut failures = Vec::new();
    let mut compare = |name: &str, scene: &PageScene, svg: &str, pdf: &Path, page: u32| {
        let (width, height) = pixels(scene);
        let svg_path = write(&folder, &format!("{name}.svg"), svg.as_bytes());
        let drawn = inkscape.render(&svg_path, width, height);
        let poppler = tools.render_rgb_sized(pdf, page, width, height);
        let comparison = Comparison::of(&poppler, &drawn);
        if !comparison.within_tolerance() {
            failures.push(format!("{name}: {comparison:?}"));
        }
    };
    for (index, named) in documents().into_iter().enumerate() {
        let document = &named.document;
        let engine = RefCell::new(TextEngine::new());
        let scenes = scenes(document, &engine);
        let engine = engine.borrow();
        let mut sources = SvgSources::new(document);
        let mut pdf_sources = PdfSources::new(document);
        if index < 18 {
            sources.text = Some(&engine);
            pdf_sources.text = Some(&engine);
        }
        let bytes = write_pdf(&scenes, &pdf_sources, &PdfOptions::default())
            .unwrap()
            .bytes;
        let pdf = write(&folder, &format!("{}.pdf", named.name), &bytes);
        for (page, scene) in scenes.iter().enumerate() {
            let name = format!("{}-{page}", named.name);
            if name == "shape-sampler-1" {
                continue;
            }
            let svg = write_svg(scene, &sources).unwrap();
            compare(&name, scene, &svg, &pdf, page as u32 + 1);
        }
    }
    let scene = exotic_scene();
    let document = exotic_document();
    let svg = write_svg(&scene, &SvgSources::new(&document)).unwrap();
    let bytes = write_pdf(
        std::slice::from_ref(&scene),
        &PdfSources::new(&document),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let pdf = write(&folder, "exotic.pdf", &bytes);
    compare("exotic", &scene, &svg, &pdf, 1);
    assert!(
        failures.is_empty(),
        "(SVGs and renders in {}): {failures:#?}",
        folder.display()
    );
}

/// A resource of `bytes`, as a document writes it.
fn resource(bytes: &[u8], media_type: &str) -> Value {
    json!({
        "sha256": sha256_hex(bytes),
        "name": "resource",
        "mediaType": media_type,
        "byteLength": bytes.len(),
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    })
}

/// A validated document of one page `size` µm square with `elements` and
/// `resources`, and a PDF profile `o`.
fn document(size: i64, elements: Value, resources: Vec<Value>) -> StudioDocument {
    let value = json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "svg-pages",
        "title": "SVG pages",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
        "resources": resources,
        "pages": [{"id": "p", "size": {"width": size, "height": size}, "elements": elements}]
    });
    validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// The scene of page `p` of `document` through its profile `o`.
fn scene(document: &StudioDocument) -> PageScene {
    build_page_by_id(document, "p", "o", &SceneOptions::default()).unwrap()
}

/// The SVG of page `p` of `document`, which [`safety::check`] passes.
fn svg_of(document: &StudioDocument) -> String {
    let svg = write_svg(&scene(document), &SvgSources::new(document)).unwrap();
    safety::check(&svg).unwrap_or_else(|why| panic!("{why}: {svg}"));
    svg
}

/// An RGBA PNG `width` by `height`, each pixel from `pixel`.
fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(pixel(x, y)));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    bytes
}

/// A placed SVG element of the resource `svg` in a box 18 mm square.
fn placed(svg: &str) -> (Value, Value) {
    let element = json!({
        "id": "svg",
        "type": "svg",
        "transform": {"x": 1000, "y": 1000, "width": 18000, "height": 18000},
        "resource": sha256_hex(svg.as_bytes()),
    });
    (element, resource(svg.as_bytes(), "image/svg+xml"))
}

/// A QR code element `qr` of `qr_data` and a barcode element `barcode` of
/// `barcode_data`, with the fields of `qr` and `barcode` added.
fn codes(qr_data: &str, qr: Value, barcode_data: &str, barcode: Value) -> Value {
    let mut elements = json!([
        {
            "id": "qr", "type": "qr-code",
            "transform": {"x": 2000, "y": 2000, "width": 16000, "height": 16000},
            "data": qr_data, "errorCorrection": "M"
        },
        {
            "id": "barcode", "type": "barcode",
            "transform": {"x": 20000, "y": 2000, "width": 36000, "height": 14000},
            "data": barcode_data, "symbology": "code128"
        }
    ]);
    for (index, extra) in [qr, barcode].into_iter().enumerate() {
        for (key, value) in extra.as_object().unwrap() {
            elements[index][key] = value.clone();
        }
    }
    elements
}

/// Acceptance criterion 2: the SVG of a page with a QR code and a barcode
/// gives back both, each with its data and its settings, when today's
/// reader reads each code's group, as a design tool saves one graphic of
/// the page; markup and quotes in the data come back as they were. Today's
/// reader reads one graphic, so it reads the whole page of two codes as
/// nothing, and a page of one QR code whole. A barcode with its
/// human-readable line, whose line the SVG draws as dots where today's
/// reader wants a `<text>` (story E4-30: an outlined SVG has no `<text>`),
/// keeps its markers but is not read back until story E5-15.
#[test]
fn a_page_with_a_qr_code_and_a_barcode_gives_both_back_to_today_s_reader() {
    let qr_data = "https://example.com/p/MUG-001?a=1&b=\"<2>\"";
    let page = document(
        60000,
        codes(
            qr_data,
            json!({"errorCorrection": "Q", "quietZone": 2}),
            "MUG-'001'",
            json!({"humanReadable": false}),
        ),
        Vec::new(),
    );
    let svg = svg_of(&page);
    let read: Vec<Option<reader::Imported>> = reader::codes(&svg)
        .iter()
        .map(|code| reader::read(code))
        .collect();
    assert_eq!(
        read,
        [
            Some(reader::Imported::Qr {
                data: qr_data.to_owned(),
                error_correction: "Q".to_owned(),
                quiet_zone: Some(2),
                fit_to_box: false,
            }),
            Some(reader::Imported::Barcode {
                data: "MUG-'001'".to_owned(),
                symbology: "code128".to_owned(),
                human_readable: false,
            }),
        ],
        "{svg}"
    );
    assert_eq!(reader::read(&svg), None, "two codes are no single graphic");

    // One fitted QR code alone on its page: today's reader reads the page.
    let alone = document(
        20000,
        json!([{
            "id": "qr", "type": "qr-code",
            "transform": {"x": 2000, "y": 2000, "width": 16000, "height": 16000},
            "data": "MUG-001", "errorCorrection": "H", "quietZone": 0, "fitToBox": true
        }]),
        Vec::new(),
    );
    assert_eq!(
        reader::read(&svg_of(&alone)),
        Some(reader::Imported::Qr {
            data: "MUG-001".to_owned(),
            error_correction: "H".to_owned(),
            quiet_zone: Some(0),
            fit_to_box: true,
        })
    );

    // Every symbology keeps its markers, UPC-A by the name `upca`; the
    // human-readable line is a second path.
    for (symbology, data, name) in [
        ("ean13", "4006381333931", "ean13"),
        ("upc-a", "036000291452", "upca"),
        ("code39", "MB-42", "code39"),
        ("code128", "MUG-001", "code128"),
    ] {
        let page = document(
            60000,
            codes(
                "x",
                json!({}),
                data,
                json!({"symbology": symbology, "humanReadable": true}),
            ),
            Vec::new(),
        );
        let svg = svg_of(&page);
        let parsed = roxmltree::Document::parse(&svg).unwrap();
        let group = parsed
            .descendants()
            .find(|found| found.attribute("data-mb") == Some("barcode"))
            .unwrap();
        assert_eq!(group.attribute("data-mb-data"), Some(data));
        assert_eq!(group.attribute("data-mb-symbology"), Some(name));
        assert_eq!(group.attribute("data-mb-human-readable"), Some("true"));
        let children: Vec<_> = group
            .children()
            .filter(|child| child.is_element())
            .collect();
        assert_eq!(children.len(), 2, "{symbology}");
        assert!(
            children
                .iter()
                .all(|child| child.tag_name().name() == "path")
        );
        assert_eq!(children[0].attribute("fill"), Some("black"));
        let code = reader::codes(&svg).remove(1);
        assert_eq!(reader::read(&code), None, "{symbology}: no <text>");
    }
}

/// The page of a template: each code's `data-mb-template` holds the data
/// of the template's page, with its expression, where that has one, and
/// `data-mb-data` the record's.
#[test]
fn a_code_s_template_expression_is_its_data_mb_template() {
    let template = document(
        60000,
        codes(
            "https://example.com/p/{{sku}}",
            json!({}),
            "MUG-001",
            json!({"humanReadable": false}),
        ),
        Vec::new(),
    );
    let filled = document(
        60000,
        codes(
            "https://example.com/p/MUG-001",
            json!({}),
            "MUG-001",
            json!({"humanReadable": false}),
        ),
        Vec::new(),
    );
    let mut sources = SvgSources::new(&filled);
    sources.template = Some(&template.pages[0]);
    let svg = write_svg(&scene(&filled), &sources).unwrap();
    safety::check(&svg).unwrap();
    let parsed = roxmltree::Document::parse(&svg).unwrap();
    let markers: Vec<(Option<&str>, Option<&str>)> = parsed
        .descendants()
        .filter(|found| found.has_attribute("data-mb"))
        .map(|found| {
            (
                found.attribute("data-mb-data"),
                found.attribute("data-mb-template"),
            )
        })
        .collect();
    assert_eq!(
        markers,
        [
            (
                Some("https://example.com/p/MUG-001"),
                Some("https://example.com/p/{{sku}}")
            ),
            (Some("MUG-001"), None),
        ]
    );
    // Without the template's page, no `data-mb-template`.
    assert!(!svg_of(&filled).contains("data-mb-template"));
}

/// Acceptance criterion 3 on pages written to attack the backend: a placed
/// SVG with a script, event handlers, a style sheet, a foreign object,
/// links, external images and uses, an SVG image of a data URL and CSS
/// URLs; codes whose data closes the attribute and opens a script, or
/// holds a character XML cannot hold; and resources whose bytes are not
/// their media type's. No SVG holds a script, a reference outside the
/// file, or the placed SVG's markup, and a resource that is not a PNG or a
/// JPEG is refused.
#[test]
fn no_svg_holds_a_script_an_external_reference_or_a_placed_svg_s_markup() {
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let inner = r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><script>alert("mb-hostile")</script><rect width="4" height="4" fill="red"/></svg>"#;
    let picture = png(2, 2, |x, y| [x as u8 * 200, y as u8 * 200, 0, 255]);
    // References that the scene's check of a placed SVG
    // (`v5::resources::refers_outside`) lets through: quoted CSS URLs,
    // relative files, `javascript:` and a data URL of an SVG.
    let hostile = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10" onload="alert('mb-hostile')">
            <style>@import url("https://example.com/mb-hostile.css"); rect {{ stroke: url('https://example.com/mb-hostile#p') }}</style>
            <script type="text/javascript">alert("mb-hostile")</script>
            <script xlink:href="mb-hostile.js"/>
            <defs><linearGradient id="mb-hostile-g" xlink:href="mb-hostile.svg#g"/></defs>
            <a xlink:href="javascript:alert('mb-hostile')"><rect x="0" y="0" width="5" height="5" fill="#00ff00" onclick="alert('mb-hostile')"/></a>
            <rect x="5" y="0" width="5" height="5" style="fill:url('https://example.com/mb-hostile#f')"/>
            <foreignObject width="10" height="10"><div xmlns="http://www.w3.org/1999/xhtml">mb-hostile</div></foreignObject>
            <image x="0" y="5" width="2" height="2" xlink:href="mb-hostile.png"/>
            <image x="2" y="5" width="2" height="2" href="//example.com/mb-hostile.png"/>
            <image x="4" y="5" width="2" height="2" href="data:image/svg+xml;base64,{inner}"/>
            <image x="6" y="5" width="2" height="2" href="data:image/png;base64,{png}"/>
            <use xlink:href="mb-hostile.svg#a"/>
            <text x="0" y="9" font-size="2">mb-hostile</text>
            <!-- mb-hostile -->
        </svg>"##,
        inner = encode(inner.as_bytes()),
        png = encode(&picture),
    );
    let (element, svg_resource) = placed(&hostile);
    let page = document(20000, json!([element]), vec![svg_resource]);
    let svg = svg_of(&page);
    for marker in [
        "mb-hostile",
        "example.com",
        "javascript",
        "svg+xml",
        "file:",
        "<script",
        "<style",
        "<text",
        "onload",
        "onclick",
    ] {
        assert!(!svg.contains(marker), "{marker}: {svg}");
    }
    // The placed SVG's shapes and its PNG are drawn, from the scene.
    assert!(svg.contains("fill=\"#00ff00\""), "{svg}");
    assert!(svg.contains("data:image/png;base64,"), "{svg}");
    // One that refers to the web is refused before any SVG is written.
    let (element, svg_resource) =
        placed(&hostile.replace("mb-hostile.png", "https://example.com/a.png"));
    let page = document(20000, json!([element]), vec![svg_resource]);
    let error = build_page_by_id(&page, "p", "o", &SceneOptions::default()).unwrap_err();
    assert_eq!(error.code, SceneErrorCode::Resource);

    // Code data that closes its attribute, opens a script and holds every
    // markup character comes back as it was, as an attribute's value.
    let attack = "\"/><script>alert('mb')</script><g a='&amp;";
    let page = document(
        60000,
        codes(attack, json!({}), "<&>\"'", json!({"humanReadable": false})),
        Vec::new(),
    );
    let svg = svg_of(&page);
    let parsed = roxmltree::Document::parse(&svg).unwrap();
    let data: Vec<&str> = parsed
        .descendants()
        .filter_map(|found| found.attribute("data-mb-data"))
        .collect();
    assert_eq!(data, [attack, "<&>\"'"]);

    // Data with a character XML cannot hold, even as a reference: the
    // markers but the data are written, and the SVG parses.
    let page = document(
        20000,
        json!([{
            "id": "qr", "type": "qr-code",
            "transform": {"x": 2000, "y": 2000, "width": 16000, "height": 16000},
            "data": "a\u{1}b\u{0}", "errorCorrection": "L"
        }]),
        Vec::new(),
    );
    let svg = svg_of(&page);
    assert!(svg.contains("data-mb=\"qr\""), "{svg}");
    assert!(!svg.contains("data-mb-data"), "{svg}");
    assert_eq!(reader::read(&svg), None);

    // A scene whose image names a resource that is not a PNG or a JPEG,
    // or whose bytes are not its media type's: refused, not written.
    let markup = hostile.as_bytes();
    for (bytes, media_type) in [
        (markup, "image/svg+xml"),
        (markup, "image/png"),
        (markup, "image/jpeg"),
        (picture.as_slice(), "image/jpeg"),
    ] {
        let mut value = serde_json::to_value(document(20000, json!([]), Vec::new())).unwrap();
        value["resources"] = json!([resource(bytes, media_type)]);
        let with: StudioDocument = serde_json::from_value(value).unwrap();
        let error =
            write_svg(&image_scene(&sha256_hex(bytes)), &SvgSources::new(&with)).unwrap_err();
        assert_eq!(
            (error.code, error.element),
            (SvgErrorCode::Resource, Some(0)),
            "{media_type}"
        );
    }
}

/// A scene of one element, an image of the resource `hash`, 2 pixels
/// square, stretched over 10 mm.
fn image_scene(hash: &str) -> PageScene {
    PageScene::from_json(
        &json!({
            "size": {"width": 20000.0, "height": 20000.0},
            "trim": {"shape": "rectangle", "cornerRadius": 0.0},
            "bleed": 0.0,
            "items": [{"type": "group", "element": 0, "items": [{
                "type": "image",
                "bounds": {"x": 0.0, "y": 0.0, "width": 10000.0, "height": 10000.0},
                "resource": hash,
                "pixels": {"width": 2, "height": 2},
                "source": {"x": 0.0, "y": 0.0, "width": 2.0, "height": 2.0},
                "target": {"x": 0.0, "y": 0.0, "width": 10000.0, "height": 10000.0},
                "fit": "stretch",
                "alpha": 1000
            }]}]
        })
        .to_string(),
    )
    .unwrap()
}

/// The colour of resvg's render at 10 pixels a millimetre at (`x`, `y`)
/// millimetres from the top left of the page.
fn colour_at(render: &Pixmap, x: f64, y: f64) -> [u8; 3] {
    let pixel = render
        .pixel((x * 10.0) as u32, (y * 10.0) as u32)
        .unwrap()
        .demultiply();
    [pixel.red(), pixel.green(), pixel.blue()]
}

/// Task 2 on a shape: a translucent rectangle filled red and outlined blue,
/// its outline inside its box over its fill, is one `<g opacity>`, its
/// element's, and resvg composites it once, so its outline is blue at half
/// over white, and not over its own fill. A placed SVG's own group opacity
/// is a `<g opacity>` of its own, inside its element's.
#[test]
fn a_translucent_shape_s_outline_does_not_darken_its_fill() {
    let shape = json!({
        "id": "r",
        "type": "rectangle",
        "opacity": 500,
        "transform": {"x": 2000, "y": 2000, "width": 16000, "height": 16000},
        "fill": {"type": "solid", "color": "#FF0000"},
        "stroke": {"paint": {"type": "solid", "color": "#0000FF"}, "width": 4000}
    });
    let page = document(20000, json!([shape]), Vec::new());
    let svg = svg_of(&page);
    assert!(
        svg.contains(
            "<g opacity=\"0.5\"><rect x=\"4\" y=\"4\" width=\"12\" height=\"12\" fill=\"#ff0000\" \
             stroke=\"#0000ff\" stroke-width=\"4\"/></g>"
        ),
        "{svg}"
    );
    let drawn = render(&svg, 200, 200);
    // The outline runs 4 mm wide inside the box, from 2 to 6 mm; the fill
    // shows from 6 to 14 mm.
    for (x, y, expected) in [(4.0, 10.0, [127, 127, 255]), (10.0, 10.0, [255, 127, 127])] {
        let colour = colour_at(&drawn, x, y);
        assert!(
            compare::distance(colour, expected) <= 2,
            "({x}, {y}) mm is {colour:?}, not {expected:?}"
        );
    }
    // An outline that paints nothing still insets the fill, as
    // `Shape::outline` insets it and the canvas draws it.
    let mut clear = shape.clone();
    clear["stroke"]["paint"]["color"] = json!("#0000FF00");
    let svg = svg_of(&document(20000, json!([clear]), Vec::new()));
    assert!(
        svg.contains(
            "<g opacity=\"0.5\"><rect x=\"4\" y=\"4\" width=\"12\" height=\"12\" \
             fill=\"#ff0000\"/></g>"
        ),
        "{svg}"
    );

    let drawing = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <g opacity="0.4"><rect x="1" y="1" width="6" height="6" fill="#0000ff"/>
        <rect x="3" y="3" width="6" height="6" fill="#0000ff"/></g></svg>"##;
    let (mut element, svg_resource) = placed(drawing);
    element["opacity"] = json!(500);
    let page = document(20000, json!([element]), vec![svg_resource]);
    let svg = svg_of(&page);
    assert!(svg.contains(" opacity=\"0.5\">"), "{svg}");
    assert!(svg.contains("<g opacity=\"0.4\">"), "{svg}");
    assert!(!svg.contains("fill-opacity"), "{svg}");
    // Where the two squares overlap, white times 1 - 0.5 x 0.4, once.
    let drawn = render(&svg, 200, 200);
    let overlap = colour_at(&drawn, 1.0 + 5.0 * 1.8, 1.0 + 5.0 * 1.8);
    assert!(
        compare::distance(overlap, [204, 204, 255]) <= 2,
        "{overlap:?}"
    );
}

/// A shape item: a rectangle `side` square at (`x`, `y`) filled with
/// `paint`, at `alpha`.
fn square(x: f64, y: f64, side: f64, paint: Value, alpha: u16) -> Value {
    json!({
        "type": "shape",
        "bounds": {"x": x, "y": y, "width": side, "height": side},
        "geometry": {"kind": "rect", "radius": 0.0},
        "fill": paint,
        "alpha": alpha
    })
}

/// A hand-written scene of what no golden draws, E4-23's and more: a group
/// turned by 30 degrees and clipped to the union of two rectangles, one
/// clipped to the intersection of a rectangle and an even-odd path, one to
/// the union of a rectangle and an intersection (a mask), an image group's
/// matrix, a placed SVG's own opacity inside a translucent element, radial
/// gradients of an ellipse with a focus that repeat and reflect, in a fill
/// and in an outline, a linear one that repeats, dashes with an offset, a
/// gradient from opaque to translucent, one clipped to the union of a
/// rectangle and an even-odd path with a hole, an image drawn twice, once
/// cropped, a cover image that runs past its box on both sides, and a
/// background in a bleed.
fn exotic_scene() -> PageScene {
    let picture = sha256_hex(&exotic_picture());
    let image = |element: usize,
                 bounds: [f64; 4],
                 source: [f64; 4],
                 target: [f64; 4],
                 fit: &str| {
        let rect = |[x, y, width, height]: [f64; 4]| json!({"x": x, "y": y, "width": width, "height": height});
        json!({
            "type": "group", "element": element,
            "items": [{
                "type": "image", "bounds": rect(bounds), "resource": picture,
                "pixels": {"width": 8, "height": 4}, "source": rect(source),
                "target": rect(target), "fit": fit, "alpha": 1000
            }]
        })
    };
    let solid = |colour: &str| json!({"type": "solid", "colour": colour});
    let point = |x: f64, y: f64| json!({"x": x, "y": y});
    let stops = json!([
        {"offset": 0, "colour": "#ff0000"},
        {"offset": 500, "colour": "#ffff0080"},
        {"offset": 1000, "colour": "#0000ff"}
    ]);
    let radial = |x: f64, y: f64, spread: &str| {
        json!({
            "type": "elliptical", "centre": point(x, y),
            "radiusX": point(3000.0, 1000.0), "radiusY": point(-500.0, 2000.0),
            "focus": point(x + 600.0, y + 300.0), "stops": stops, "spread": spread
        })
    };
    let rect_clip = |x: f64, y: f64, width: f64, height: f64| json!({"kind": "rect", "x": x, "y": y, "width": width, "height": height});
    let scene = json!({
        "size": {"width": 80000.0, "height": 60000.0},
        "trim": {"shape": "rectangle", "cornerRadius": 0.0},
        "bleed": 2000.0,
        "background": solid("#f0f0e0"),
        "items": [
            {
                "type": "group", "element": 0,
                "transform": {
                    "kind": "rotate", "millidegrees": 30000, "centre": point(15000.0, 15000.0)
                },
                "clip": {"kind": "union", "clips": [
                    rect_clip(5000.0, 5000.0, 10000.0, 8000.0),
                    rect_clip(12000.0, 14000.0, 12000.0, 9000.0)
                ]},
                "items": [square(2000.0, 2000.0, 26000.0, solid("#208020"), 1000)]
            },
            {
                "type": "group", "element": 1,
                "clip": {"kind": "intersection", "clips": [
                    rect_clip(32000.0, 4000.0, 20000.0, 20000.0),
                    {"kind": "path", "fillRule": "evenodd", "commands": [
                        {"M": point(30000.0, 2000.0)}, {"L": point(50000.0, 2000.0)},
                        {"L": point(50000.0, 22000.0)}, {"L": point(30000.0, 22000.0)}, "Z",
                        {"M": point(36000.0, 8000.0)}, {"L": point(44000.0, 8000.0)},
                        {"L": point(44000.0, 16000.0)}, {"L": point(36000.0, 16000.0)}, "Z"
                    ]}
                ]},
                "items": [square(28000.0, 0.0, 30000.0, solid("#a03060"), 1000)]
            },
            {
                "type": "group", "element": 2,
                "items": [{
                    "type": "group",
                    "transform": {
                        "kind": "matrix", "a": 0.8, "b": 0.6, "c": -0.6, "d": 0.8,
                        "e": 64000.0, "f": 2000.0
                    },
                    "items": [square(0.0, 0.0, 12000.0, solid("#3050c0"), 1000)]
                }]
            },
            {
                "type": "group", "element": 3,
                "items": [
                    square(4000.0, 32000.0, 20000.0, solid("#000000"), 600),
                    {
                        "type": "group", "opacity": 400,
                        "items": [{
                            "type": "shape",
                            "bounds": {"x": 8000.0, "y": 36000.0, "width": 12000.0, "height": 12000.0},
                            "geometry": {"kind": "ellipse"}, "fill": solid("#ffcc00"),
                            "stroke": {
                                "paint": solid("#00ffff"), "width": 2000.0,
                                "cap": "butt", "join": "miter"
                            },
                            "alpha": 600
                        }]
                    }
                ]
            },
            {
                "type": "group", "element": 4,
                "items": [square(28000.0, 34000.0, 16000.0, radial(36000.0, 42000.0, "repeat"), 1000)]
            },
            {
                "type": "group", "element": 5,
                "items": [square(48000.0, 34000.0, 16000.0, radial(56000.0, 42000.0, "reflect"), 1000)]
            },
            {
                "type": "group", "element": 6,
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 66000.0, "y": 24000.0, "width": 12000.0, "height": 16000.0},
                    "geometry": {"kind": "rect", "radius": 0.0},
                    "fill": {
                        "type": "axial", "start": point(68000.0, 26000.0),
                        "end": point(71000.0, 28000.0), "stops": stops, "spread": "repeat"
                    },
                    "stroke": {
                        "paint": solid("#202020"), "width": 600.0, "dash": [2000.0, 1000.0, 500.0],
                        "dashOffset": 700.0, "cap": "round", "join": "round"
                    },
                    "alpha": 1000
                }]
            },
            {
                "type": "group", "element": 7,
                "clip": {"kind": "union", "clips": [
                    rect_clip(4000.0, 50000.0, 6000.0, 8000.0),
                    {"kind": "intersection", "clips": [
                        rect_clip(12000.0, 48000.0, 12000.0, 12000.0),
                        {"kind": "path", "fillRule": "nonzero", "commands": [
                            {"M": point(18000.0, 46000.0)}, {"L": point(28000.0, 56000.0)},
                            {"L": point(18000.0, 66000.0)}, {"L": point(8000.0, 56000.0)}, "Z"
                        ]}
                    ]}
                ]},
                "items": [square(2000.0, 46000.0, 24000.0, solid("#c06010"), 1000)]
            },
            {
                "type": "group", "element": 8,
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 46000.0, "y": 52000.0, "width": 20000.0, "height": 6000.0},
                    "geometry": {"kind": "rect", "radius": 2000.0},
                    "fill": {
                        "type": "axial", "start": point(46000.0, 52000.0),
                        "end": point(66000.0, 52000.0), "spread": "pad", "stops": [
                            {"offset": 0, "colour": "#000000"},
                            {"offset": 1000, "colour": "#ffffff80"}
                        ]
                    },
                    "alpha": 1000
                }]
            },
            {
                "type": "group", "element": 9,
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 69000.0, "y": 46000.0, "width": 7000.0, "height": 7000.0},
                    "geometry": {"kind": "rect", "radius": 0.0},
                    "stroke": {
                        "paint": {
                            "type": "elliptical", "centre": point(75000.0, 52000.0),
                            "radiusX": point(1500.0, 0.0), "radiusY": point(0.0, 1200.0),
                            "focus": point(75500.0, 52300.0), "stops": stops, "spread": "repeat"
                        },
                        "width": 3000.0, "cap": "butt", "join": "miter"
                    },
                    "alpha": 1000
                }]
            },
            {
                "type": "group", "element": 10,
                "clip": {"kind": "union", "clips": [
                    {"kind": "path", "fillRule": "evenodd", "commands": [
                        {"M": point(28000.0, 52000.0)}, {"L": point(37000.0, 52000.0)},
                        {"L": point(37000.0, 59000.0)}, {"L": point(28000.0, 59000.0)}, "Z",
                        {"M": point(30000.0, 54000.0)}, {"L": point(35000.0, 54000.0)},
                        {"L": point(35000.0, 57000.0)}, {"L": point(30000.0, 57000.0)}, "Z"
                    ]},
                    rect_clip(39000.0, 53000.0, 4000.0, 5000.0)
                ]},
                "items": [{
                    "type": "shape",
                    "bounds": {"x": 26000.0, "y": 51000.0, "width": 19000.0, "height": 9000.0},
                    "geometry": {"kind": "rect", "radius": 0.0},
                    "fill": solid("#2050a0"),
                    "alpha": 1000
                }]
            },
            image(
                11,
                [28000.0, 24000.0, 8000.0, 8000.0],
                [0.0, 0.0, 8.0, 4.0],
                [28000.0, 24000.0, 8000.0, 8000.0],
                "stretch"
            ),
            image(
                12,
                [40000.0, 24000.0, 8000.0, 8000.0],
                [2.0, 0.0, 4.0, 4.0],
                [40000.0, 24000.0, 8000.0, 8000.0],
                "stretch"
            ),
            image(
                13,
                [52000.0, 24000.0, 10000.0, 8000.0],
                [0.0, 0.0, 8.0, 4.0],
                [49000.0, 24000.0, 16000.0, 8000.0],
                "cover"
            )
        ]
    });
    PageScene::from_json(&scene.to_string()).unwrap_or_else(|error| panic!("{error}"))
}

/// The PNG the images of [`exotic_scene`] draw: 8 by 4 pixels, each its
/// own colour.
fn exotic_picture() -> Vec<u8> {
    png(8, 4, |x, y| [(x * 24) as u8, (y * 48) as u8, 200, 255])
}

/// The document [`exotic_scene`] is drawn from: its picture, and no
/// element.
fn exotic_document() -> StudioDocument {
    document(
        20000,
        json!([]),
        vec![resource(&exotic_picture(), "image/png")],
    )
}

/// The box of each element of [`exotic_scene`] that paints with a gradient,
/// is clipped to a union or draws an image, in micrometres on the page, its
/// outline included, E4-23's and this test's, a cover image's with what it
/// would spill into past its box: each is compared on its own, within
/// the tolerance but for the share, which a gradient's periods fill on
/// their own and in which an error in one element would be lost on the
/// page.
const EXOTIC_BOXES: [(&str, [f64; 4]); 9] = [
    ("radial repeat", [28_000.0, 34_000.0, 44_000.0, 50_000.0]),
    ("radial reflect", [48_000.0, 34_000.0, 64_000.0, 50_000.0]),
    ("linear repeat", [65_500.0, 23_500.0, 78_500.0, 40_500.0]),
    ("radial outline", [67_500.0, 44_500.0, 77_500.0, 54_500.0]),
    (
        "union with a hole",
        [26_000.0, 51_000.0, 45_000.0, 60_000.0],
    ),
    ("mask", [2_000.0, 46_000.0, 26_000.0, 60_000.0]),
    ("translucent stop", [46_000.0, 52_000.0, 66_000.0, 58_000.0]),
    ("images", [27_000.0, 23_000.0, 49_000.0, 33_000.0]),
    ("cover image", [48_000.0, 23_000.0, 65_500.0, 33_000.0]),
];

/// Task 2 on what no golden draws: unions and intersections of clips, a
/// mask among them, under a rotation, an image group's matrix, a placed
/// SVG's opacity inside its element's, radial gradients of an ellipse with
/// a focus that repeat and reflect, in a fill and in an outline, a linear
/// one that repeats, round dashes with an offset, a union of clips with an
/// even-odd path, a gradient from opaque to translucent and a background in
/// the bleed: resvg draws the SVG as poppler draws the PDF backend's page,
/// within [`Comparison`]'s tolerance on the page and but for the share in
/// each box of [`EXOTIC_BOXES`].
#[test]
fn clips_transforms_and_paints_no_golden_draws_draw_as_the_pdf_backend_draws_them() {
    let test = "clips_transforms_and_paints_no_golden_draws_draw_as_the_pdf_backend_draws_them";
    let scene = exotic_scene();
    let page = exotic_document();
    let svg = write_svg(&scene, &SvgSources::new(&page)).unwrap();
    safety::check(&svg).unwrap();
    assert!(svg.contains("<mask "), "{svg}");
    assert!(svg.contains("gradientTransform=\"matrix("), "{svg}");
    assert!(svg.contains("spreadMethod=\"reflect\""), "{svg}");
    // The picture drawn three times is defined once and used each time,
    // each in a group clipped to its viewport's box.
    assert_eq!(svg.matches("<image ").count(), 1, "{svg}");
    assert_eq!(svg.matches("<use ").count(), 3, "{svg}");
    assert_eq!(svg.matches("><svg ").count(), 3, "{svg}");
    let Some(tools) = PdfTools::find(test, &[Tool::Pdftoppm]) else {
        return;
    };
    let bytes = write_pdf(
        std::slice::from_ref(&scene),
        &PdfSources::new(&page),
        &PdfOptions::default(),
    )
    .unwrap()
    .bytes;
    let folder = pdf_support::scratch(test);
    let pdf = write(&folder, "exotic.pdf", &bytes);
    write(&folder, "exotic.svg", svg.as_bytes());
    let (width, height) = pixels(&scene);
    let poppler = tools.render_rgb_sized(&pdf, 1, width, height);
    let resvg = render(&svg, width, height);
    resvg.save_png(folder.join("exotic-resvg.png")).unwrap();
    let mut failures = Vec::new();
    let comparison = Comparison::of(&poppler, &resvg);
    if !comparison.within_tolerance() {
        failures.push(format!("the page: {comparison:?}"));
    }
    for (name, [left, top, right, bottom]) in EXOTIC_BOXES {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pixel = |micrometres: f64| ((micrometres + scene.bleed) * SCALE).round() as u32;
        let region = [pixel(left), pixel(top), pixel(right), pixel(bottom)];
        let comparison = Comparison::within(&poppler, &resvg, region);
        if !comparison.within_tolerance_in_a_box() {
            failures.push(format!("{name}: {comparison:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{failures:#?} (renders in {})",
        folder.display()
    );
}

/// The same scene gives the same bytes; a page whose image's bytes are
/// missing, or not an image, or whose size is no page's, is refused.
#[test]
fn the_same_scene_gives_the_same_bytes_and_a_page_that_cannot_be_drawn_is_refused() {
    let engine = RefCell::new(TextEngine::new());
    let named = documents()
        .into_iter()
        .find(|named| named.name == "label-thermal")
        .unwrap();
    let scenes = scenes(&named.document, &engine);
    let sources = SvgSources::new(&named.document);
    let first = write_svg(&scenes[0], &sources).unwrap();
    assert_eq!(first, write_svg(&scenes[0], &sources).unwrap());
    let page = exotic_document();
    let exotic = write_svg(&exotic_scene(), &SvgSources::new(&page)).unwrap();
    assert_eq!(
        exotic,
        write_svg(&exotic_scene(), &SvgSources::new(&page)).unwrap()
    );

    let picture = png(2, 2, |_, _| [0, 0, 0, 255]);
    let hash = sha256_hex(&picture);
    let element = json!({
        "id": "i", "type": "image",
        "transform": {"x": 1000, "y": 1000, "width": 8000, "height": 8000},
        "resource": hash,
    });
    let whole = document(
        10000,
        json!([element]),
        vec![resource(&picture, "image/png")],
    );
    let drawn = scene(&whole);
    let with_data = |data: Option<&str>| -> StudioDocument {
        let mut value = serde_json::to_value(&whole).unwrap();
        let resource = value["resources"][0].as_object_mut().unwrap();
        match data {
            Some(data) => resource.insert("dataBase64".into(), json!(data)),
            None => resource.remove("dataBase64"),
        };
        serde_json::from_value(value).unwrap()
    };
    let missing = write_svg(&drawn, &SvgSources::new(&with_data(None))).unwrap_err();
    assert_eq!(
        (missing.code, missing.element),
        (SvgErrorCode::ResourceMissing, Some(0))
    );
    assert_eq!(missing.code.as_str(), "svg.resource_missing");
    let unread = write_svg(&drawn, &SvgSources::new(&with_data(Some("bm90IGEgUE5H")))).unwrap_err();
    assert_eq!(
        (unread.code, unread.element),
        (SvgErrorCode::Resource, Some(0))
    );
    assert_eq!(
        unread.to_string(),
        "svg.resource: An image or a font cannot be read. (element 0)"
    );
    let mut flat = drawn.clone();
    flat.size.height = 0.0;
    let size = write_svg(&flat, &SvgSources::new(&whole)).unwrap_err();
    assert_eq!((size.code, size.element), (SvgErrorCode::PageSize, None));
    // An image the store holds, which the document leaves out.
    let mut store = mb_studio_render::store::ResourceStore::new();
    store.put(&hash, "image/png", picture.clone()).unwrap();
    let without = with_data(None);
    let mut sources = SvgSources::new(&without);
    sources.store = Some(&store);
    let svg = write_svg(&drawn, &sources).unwrap();
    assert_eq!(svg, write_svg(&drawn, &SvgSources::new(&whole)).unwrap());

    // Each page's ids begin with a prefix of their own, so that two pages
    // inlined in one document share none.
    let prefix = |svg: &str| {
        let at = svg.find(" id=\"mb-").unwrap() + " id=\"".len();
        svg[at..at + "mb-01234567-".len()].to_owned()
    };
    for page in [&exotic, &svg] {
        let own = format!(" id=\"{}", prefix(page));
        assert_eq!(page.matches(" id=\"").count(), page.matches(&own).count());
    }
    assert_ne!(prefix(&exotic), prefix(&svg));
}

/// Story E4-51 after story E4-29: a frame that mixes the bitmap face with
/// an outline face writes an SVG that holds nothing unsafe, in which resvg
/// fills every dot the scene's bitmap text lights and draws the outline
/// text beside it. The PDF profile has no dpi: the cells are on decision
/// 20's grid.
#[test]
fn a_frame_that_mixes_the_bitmap_face_with_an_outline_face_writes_its_cells_and_its_outlines() {
    let face = fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/layout/fonts/dejavu-sans-400.ttf"
    ))
    .unwrap();
    let value = json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "svg-mixed",
        "title": "SVG mixed",
        "createdAt": "2026-12-29T10:00:00Z",
        "modifiedAt": "2026-12-29T10:00:00Z",
        "display": {"unit": "mm"},
        "outputs": [{"id": "o", "name": "PDF", "kind": "pdf", "colour": {"space": "srgb"}}],
        "resources": [resource(&face, "font/ttf")],
        "fonts": [
            {"id": "bm", "family": "Built-in 8x8", "weight": 400, "style": "normal",
             "source": {"builtin": "bitmap-8x8"}},
            {"id": "dv", "family": "DejaVu Sans", "weight": 400, "style": "normal",
             "source": {"resource": sha256_hex(&face)}},
        ],
        "stories": [{
            "id": "s", "defaults": {"font": "dv", "size": 3000}, "text": "Mug CUP 350 tea",
            "runs": [{"text": "Mug "}, {"text": "CUP 350", "font": "bm"}, {"text": " tea"}],
        }],
        "pages": [{"id": "p", "size": {"width": 40000, "height": 40000}, "elements": [{
            "id": "t", "type": "text", "story": "s", "overflow": "word-wrap",
            "transform": {"x": 5000, "y": 5000, "width": 30000, "height": 20000},
        }]}]
    });
    let mixed = validate_value(value, Container::Flat, &DocumentLimits::default())
        .unwrap_or_else(|errors| panic!("{errors:?}"));
    let engine = RefCell::new(TextEngine::new());
    let options = SceneOptions {
        text: Some(&engine),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&mixed, "p", "o", &options).unwrap();
    let mut runs = Vec::new();
    let mut texts = Vec::new();
    for item in &scene.items {
        let Item::Group(group) = item else { continue };
        for item in &group.items {
            match item {
                Item::GlyphRun(run) => runs.push(run.clone()),
                Item::BitmapText(text) => texts.push(text.clone()),
                _ => {}
            }
        }
    }
    runs.retain(|run| !run.text.trim().is_empty());
    let words: Vec<&str> = runs.iter().map(|run| run.text.trim()).collect();
    assert_eq!((words.as_slice(), texts.len()), (&["Mug", "tea"][..], 1));
    let engine = engine.borrow();
    let mut sources = SvgSources::new(&mixed);
    sources.text = Some(&engine);
    let svg = write_svg(&scene, &sources).unwrap();
    safety::check(&svg).unwrap_or_else(|why| panic!("{why}: {svg}"));
    // 40 pixels a millimetre: a dot at 300 dpi is more than three.
    let scale = 0.04;
    let side = (40000.0 * scale) as u32;
    let drawn = render(&svg, side, side);
    let dark = |x: f64, y: f64| {
        let pixel = drawn
            .pixel((x * scale) as u32, (y * scale) as u32)
            .unwrap()
            .demultiply();
        pixel.red() < 128
    };
    let text = &texts[0];
    let pitch = 25_400.0 / (25_400.0 / text.dot).round();
    let rectangles = text.rectangles();
    assert!(!rectangles.is_empty());
    for rectangle in &rectangles {
        let x = (rectangle.x as f64 + rectangle.width as f64 / 2.0) * pitch;
        let y = (rectangle.y as f64 + rectangle.height as f64 / 2.0) * pitch;
        assert!(dark(x, y), "{rectangle:?}");
    }
    // Each glyph run lights pixels in the box of its first glyph.
    for run in &runs {
        let glyph = &run.glyphs[0];
        let lit = (0..30).any(|across| {
            (0..30).any(|down| {
                dark(
                    glyph.x + run.size * f64::from(across) / 50.0,
                    glyph.y - run.size * f64::from(down) / 40.0,
                )
            })
        });
        assert!(lit, "{}", run.text);
    }
}
