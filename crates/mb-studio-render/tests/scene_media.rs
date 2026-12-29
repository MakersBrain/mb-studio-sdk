// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E4-07: images and placed SVGs in the scene. An image's crop is
//! exact in its pixels and its fit is as written; images are decoded once
//! per resource hash; a placed SVG becomes vector items from its usvg tree,
//! never an image of itself, and what the scene cannot draw as vectors is
//! left out and reported.
#![cfg(all(feature = "model", feature = "v5"))]

use std::io::Cursor;
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use mb_studio_render::model::{Container, DocumentLimits, StudioDocument, validate_value};
use mb_studio_render::scene::{
    Clip, Fit, Geometry, Group, ImageCache, Item, LeftOut, MAX_IMAGE_PIXELS, MAX_SVG_NESTING,
    PageScene, Paint, PathCommand, PixelSize, Point, Rect, SceneError, SceneErrorCode,
    SceneOptions, Shape, Spread, SvgPart, Transform, build_page_by_id, decode_image,
};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::{Value, json};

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

/// A 100 by 100 mm page with `elements`, and `resources`, validated.
fn make_document(elements: Value, resources: Vec<Value>) -> StudioDocument {
    validate_value(
        document_value(elements, resources),
        Container::Flat,
        &DocumentLimits::default(),
    )
    .unwrap_or_else(|errors| panic!("{errors:?}"))
}

/// The same document, not validated: one whose bytes are in a package's
/// store, or that `validate` refuses.
fn unvalidated(elements: Value, resources: Vec<Value>) -> StudioDocument {
    serde_json::from_value(document_value(elements, resources)).unwrap()
}

fn document_value(elements: Value, resources: Vec<Value>) -> Value {
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "media",
        "title": "Media",
        "createdAt": "2026-12-28T10:00:00Z",
        "modifiedAt": "2026-12-28T10:00:00Z",
        "display": {"unit": "mm"},
        "outputs": [{
            "id": "o",
            "name": "PDF",
            "kind": "pdf",
            "colour": {"space": "srgb"}
        }],
        "resources": resources,
        "pages": [{
            "id": "p",
            "size": {"width": 100000, "height": 100000},
            "elements": elements
        }]
    })
}

fn scene(document: &StudioDocument) -> PageScene {
    build_page_by_id(document, "p", "o", &SceneOptions::default()).unwrap()
}

fn error(document: &StudioDocument) -> SceneError {
    build_page_by_id(document, "p", "o", &SceneOptions::default()).unwrap_err()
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

/// A grey JPEG `width` by `height`.
fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(width, height, image::Rgb([90, 90, 90]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

fn image_element(id: &str, resource: &str, x: i64, y: i64, width: i64, height: i64) -> Value {
    json!({
        "id": id,
        "type": "image",
        "transform": {"x": x, "y": y, "width": width, "height": height},
        "resource": resource,
    })
}

fn svg_element(resource: &str, x: i64, y: i64, width: i64, height: i64) -> Value {
    json!({
        "id": "svg",
        "type": "svg",
        "transform": {"x": x, "y": y, "width": width, "height": height},
        "resource": resource,
    })
}

/// The scene of a page with one placed SVG of `text` in the box
/// `x`, `y`, `width`, `height`, in micrometres.
fn svg_scene(text: &str, x: i64, y: i64, width: i64, height: i64) -> PageScene {
    let bytes = text.as_bytes();
    let document = make_document(
        json!([svg_element(&sha256_hex(bytes), x, y, width, height)]),
        vec![resource(bytes, "image/svg+xml")],
    );
    scene(&document)
}

/// The group of the page's only element.
fn element_group(scene: &PageScene) -> &Group {
    let [Item::Group(group)] = scene.items.as_slice() else {
        panic!("one element group: {:?}", scene.items);
    };
    group
}

fn shapes(items: &[Item]) -> Vec<&Shape> {
    items
        .iter()
        .map(|item| match item {
            Item::Shape(shape) => shape,
            other => panic!("not a shape: {other:?}"),
        })
        .collect()
}

fn commands(shape: &Shape) -> &[PathCommand] {
    match &shape.geometry {
        Geometry::Path { commands, .. } => commands,
        other => panic!("not a path: {other:?}"),
    }
}

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// Every image anywhere in the items, nested groups included.
fn every_image(items: &[Item]) -> Vec<&mb_studio_render::scene::Image> {
    let mut images = Vec::new();
    for item in items {
        match item {
            Item::Image(image) => images.push(image),
            Item::Group(group) => images.extend(every_image(&group.items)),
            _ => {}
        }
    }
    images
}

#[test]
fn a_crop_is_exact_in_the_image_s_pixels_and_each_fit_is_as_written() {
    let bytes = png(7, 3, |_, _| [0, 0, 0, 255]);
    let hash = sha256_hex(&bytes);
    let mut cropped = image_element("cropped", &hash, 0, 0, 10000, 10000);
    // A third across, by permille of 7 pixels: 2.331 to 4.662 pixels.
    cropped["crop"] = json!({"x": 333, "y": 0, "width": 333, "height": 1000});
    let mut covered = image_element("covered", &hash, 20000, 0, 30000, 10000);
    covered["fit"] = json!("cover");
    let mut stretched = image_element("stretched", &hash, 60000, 0, 30000, 10000);
    stretched["fit"] = json!("stretch");
    // A crop that starts at the far edge shows nothing, and draws nothing.
    let mut empty = image_element("empty", &hash, 0, 50000, 10000, 10000);
    empty["crop"] = json!({"x": 1000, "y": 0, "width": 1, "height": 1000});
    let document = make_document(
        json!([cropped, covered, stretched, empty]),
        vec![resource(&bytes, "image/png")],
    );
    let scene = scene(&document);
    let images = every_image(&scene.items);
    let [cropped, covered, stretched] = images.as_slice() else {
        panic!("three images: {images:?}");
    };
    assert_eq!(
        cropped.pixels,
        PixelSize {
            width: 7,
            height: 3
        }
    );
    assert_eq!(cropped.source, rect(2.331, 0.0, 2.331, 3.0));
    // 2.331 by 3 pixels, contained in a square: its full height, centred.
    assert_eq!(cropped.fit, Fit::Contain);
    assert_eq!(cropped.target.height, 10000.0);
    assert_eq!(cropped.target.width, 7770.0);
    assert_eq!(cropped.target.x, 1115.0);
    // 7:3 covering 3:1: the box's height, wider than the box, centred.
    assert_eq!(covered.fit, Fit::Cover);
    assert_eq!(covered.source, rect(0.0, 0.0, 7.0, 3.0));
    assert_eq!(covered.target, rect(20000.0, -1428.571, 30000.0, 12857.143));
    assert_eq!(stretched.fit, Fit::Stretch);
    assert_eq!(stretched.target, stretched.bounds);
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

#[test]
fn images_are_decoded_once_per_resource_hash_with_their_alpha() {
    let first = png(4, 2, |x, _| [255, 0, 0, if x < 2 { 0 } else { 128 }]);
    let second = jpeg(3, 3);
    let (a, b) = (sha256_hex(&first), sha256_hex(&second));
    let document = make_document(
        json!([
            image_element("a1", &a, 0, 0, 10000, 10000),
            image_element("b1", &b, 20000, 0, 10000, 10000),
            image_element("a2", &a, 40000, 0, 10000, 10000),
            image_element("a3", &a, 60000, 0, 10000, 10000),
        ]),
        vec![
            resource(&first, "image/png"),
            resource(&second, "image/jpeg"),
        ],
    );
    let scene = scene(&document);
    let mut cache = ImageCache::new();
    for image in every_image(&scene.items) {
        let decoded = cache
            .image(&image.resource, &scene, &document, None)
            .unwrap();
        assert_eq!(
            (decoded.width, decoded.height),
            (image.pixels.width, image.pixels.height)
        );
    }
    assert_eq!(cache.decodes(), 2);
    assert_eq!(cache.len(), 2);
    // Straight alpha, kept.
    let decoded = cache.image(&a, &scene, &document, None).unwrap();
    assert_eq!(&decoded.rgba[..8], &[255, 0, 0, 0, 255, 0, 0, 0]);
    assert_eq!(&decoded.rgba[8..12], &[255, 0, 0, 128]);
    assert_eq!(cache.decodes(), 2);
    // A hash that names nothing.
    let missing = cache.image(&"00".repeat(32), &scene, &document, None);
    assert_eq!(missing.unwrap_err(), SceneErrorCode::Reference);
}

#[test]
fn an_image_is_read_from_the_store_and_refused_when_its_bytes_are_missing_or_unreadable() {
    let bytes = png(2, 2, |_, _| [0, 0, 0, 255]);
    let hash = sha256_hex(&bytes);
    let mut stored = resource(&bytes, "image/png");
    stored.as_object_mut().unwrap().remove("dataBase64");
    let document = unvalidated(
        json!([image_element("i", &hash, 0, 0, 10000, 10000)]),
        vec![stored],
    );
    let refused = error(&document);
    assert_eq!(
        refused,
        SceneError {
            code: SceneErrorCode::ResourceMissing,
            page: Some(0),
            element: Some(0),
            dots: None,
        }
    );
    assert_eq!(refused.code.as_str(), "scene.resource_missing");
    let mut store = ResourceStore::new();
    store.put(&hash, "image/png", bytes.clone()).unwrap();
    let options = SceneOptions {
        store: Some(&store),
        ..SceneOptions::default()
    };
    let scene = build_page_by_id(&document, "p", "o", &options).unwrap();
    let mut cache = ImageCache::new();
    let decoded = cache.image(&hash, &scene, &document, Some(&store)).unwrap();
    assert_eq!((decoded.width, decoded.height), (2, 2));
    let missing = ImageCache::new().image(&hash, &scene, &document, None);
    assert_eq!(missing.unwrap_err(), SceneErrorCode::ResourceMissing);

    // Bytes that are not an image.
    let junk = b"not an image at all".to_vec();
    let document = make_document(
        json!([image_element("i", &sha256_hex(&junk), 0, 0, 10000, 10000)]),
        vec![resource(&junk, "image/png")],
    );
    assert_eq!(error(&document).code, SceneErrorCode::Resource);
    assert_eq!(decode_image(&junk).unwrap_err(), SceneErrorCode::Resource);
}

/// A 1-bit grey PNG of `width` by `height` white pixels: small to write
/// however many pixels it has.
fn wide_png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    let mut writer = encoder.write_header().unwrap();
    let row = usize::try_from(width.div_ceil(8)).unwrap();
    let data = vec![0xff_u8; row * usize::try_from(height).unwrap()];
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn an_image_over_25_megapixels_is_refused_from_its_header() {
    let large = wide_png(5001, 5000);
    const { assert!(5001 * 5000 > MAX_IMAGE_PIXELS) };
    let document = make_document(
        json!([image_element("i", &sha256_hex(&large), 0, 0, 10000, 10000)]),
        vec![resource(&large, "image/png")],
    );
    let refused = error(&document);
    assert_eq!(refused.code, SceneErrorCode::ImageTooLarge);
    assert_eq!(refused.code.as_str(), "scene.image_too_large");
    assert_eq!(
        decode_image(&large).unwrap_err(),
        SceneErrorCode::ImageTooLarge
    );
    // At the limit, it is placed.
    let limit = wide_png(5000, 5000);
    let document = make_document(
        json!([image_element("i", &sha256_hex(&limit), 0, 0, 10000, 10000)]),
        vec![resource(&limit, "image/png")],
    );
    assert_eq!(every_image(&scene(&document).items).len(), 1);
}

#[test]
fn a_placed_svg_becomes_vector_shapes_contained_in_its_box_never_an_image() {
    // The corpus's SVG: 20 by 10, in a 30 mm square, scaled by 1500 and
    // centred down.
    let scene = svg_scene(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10" viewBox="0 0 20 10"><rect x="1" y="1" width="18" height="8" fill="none" stroke="#000"/><circle cx="10" cy="5" r="3"/></svg>"##,
        10000,
        10000,
        30000,
        30000,
    );
    let group = element_group(&scene);
    assert_eq!(group.element, Some(0));
    assert_eq!(
        group.clip,
        Some(Clip::Rect(rect(10000.0, 17500.0, 30000.0, 15000.0)))
    );
    assert!(every_image(&scene.items).is_empty());
    assert!(scene.embedded.is_empty() && scene.left_out.is_empty());
    let shapes = shapes(&group.items);
    let [outline, circle] = shapes.as_slice() else {
        panic!("two shapes: {shapes:?}");
    };
    assert!(outline.fill.is_none());
    let stroke = outline.stroke.as_ref().unwrap();
    // 1 user unit at 1500 micrometres each.
    assert_eq!(stroke.width, 1500.0);
    assert_eq!(
        commands(outline)[0],
        PathCommand::MoveTo(point(11500.0, 19000.0))
    );
    assert!(circle.stroke.is_none());
    assert!(matches!(circle.fill, Some(Paint::Solid { .. })));
    // The circle's rightmost point, 13 user units across and 5 down.
    assert_eq!(
        commands(circle)[0],
        PathCommand::MoveTo(point(29500.0, 25000.0))
    );
    assert_eq!(circle.bounds, rect(10000.0, 10000.0, 30000.0, 30000.0));
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

#[test]
fn a_placed_svg_keeps_its_element_s_alpha_and_its_own_opacities() {
    let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <rect width="10" height="10" fill="#ff0000" fill-opacity="0.5"/>
        <g opacity="0.5"><rect width="5" height="5" fill="#00ff00"/></g>
        <g opacity="0.25"><rect width="5" height="5" fill="#0000ff" stroke="#000"/></g>
        <g opacity="0.5"><rect width="2" height="2"/><rect x="4" width="2" height="2"/></g>
    </svg>"##;
    let bytes = text.as_bytes();
    let mut element = svg_element(&sha256_hex(bytes), 0, 0, 10000, 10000);
    element["opacity"] = json!(600);
    let document = make_document(json!([element]), vec![resource(bytes, "image/svg+xml")]);
    let scene = scene(&document);
    let group = element_group(&scene);
    let colour = |item: &Item| match item {
        Item::Shape(Shape {
            fill: Some(Paint::Solid { colour }),
            ..
        }) => colour.rgba,
        other => panic!("not a solid fill: {other:?}"),
    };
    // fill-opacity is the colour's alpha, as resvg rounds it.
    assert_eq!(colour(&group.items[0]), [255, 0, 0, 128]);
    // A group of one shape painted once: its opacity in the colour.
    assert_eq!(colour(&group.items[1]), [0, 255, 0, 128]);
    // Painted twice, or more than one shape: a group composited at its
    // opacity, inside the element.
    let Item::Group(twice) = &group.items[2] else {
        panic!("a group: {:?}", group.items[2]);
    };
    assert_eq!((twice.element, twice.opacity), (None, Some(250)));
    let Item::Group(two) = &group.items[3] else {
        panic!("a group: {:?}", group.items[3]);
    };
    assert_eq!(two.opacity, Some(500));
    assert_eq!(two.items.len(), 2);
    // Every shape carries its element's alpha.
    fn alphas(items: &[Item], out: &mut Vec<u16>) {
        for item in items {
            match item {
                Item::Shape(shape) => out.push(shape.alpha),
                Item::Group(group) => alphas(&group.items, out),
                _ => {}
            }
        }
    }
    let mut all = Vec::new();
    alphas(&group.items, &mut all);
    assert!(all.len() >= 5 && all.iter().all(|alpha| *alpha == 600));
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

#[test]
fn a_placed_svg_s_gradients_become_paints_on_the_page() {
    let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <defs>
            <linearGradient id="l" x1="0" y1="0" x2="1" y2="0" spreadMethod="reflect">
                <stop offset="0" stop-color="#ff0000"/>
                <stop offset="0.25" stop-color="#00ff00" stop-opacity="0.5"/>
                <stop offset="1" stop-color="#0000ff"/>
            </linearGradient>
            <radialGradient id="r" gradientUnits="userSpaceOnUse" cx="5" cy="5" r="4" fx="4" fy="5">
                <stop offset="0" stop-color="#ffffff"/>
                <stop offset="1" stop-color="#000000"/>
            </radialGradient>
        </defs>
        <rect x="2" y="0" width="4" height="10" fill="url(#l)" fill-opacity="0.5"/>
        <rect width="10" height="10" fill="url(#r)"/>
    </svg>"##;
    let scene = svg_scene(text, 0, 0, 10000, 10000);
    let group = element_group(&scene);
    let shapes = shapes(&group.items);
    // The bounding box's 0 to 1 across, from 2 to 6 user units: 2 to 6 mm.
    let Some(Paint::Axial {
        start,
        end,
        stops,
        spread,
    }) = &shapes[0].fill
    else {
        panic!("an axial paint: {:?}", shapes[0].fill);
    };
    assert_eq!((*start, *end), (point(2000.0, 0.0), point(6000.0, 0.0)));
    assert_eq!(*spread, Spread::Reflect);
    let offsets: Vec<u16> = stops.iter().map(|stop| stop.offset).collect();
    assert_eq!(offsets, [0, 250, 1000]);
    // Each stop's opacity times the fill's.
    let alphas: Vec<u8> = stops.iter().map(|stop| stop.colour.rgba[3]).collect();
    assert_eq!(alphas, [128, 64, 128]);
    let Some(Paint::Elliptical {
        centre,
        radius_x,
        radius_y,
        focus,
        spread,
        ..
    }) = &shapes[1].fill
    else {
        panic!("an elliptical paint: {:?}", shapes[1].fill);
    };
    assert_eq!(*centre, point(5000.0, 5000.0));
    assert_eq!(
        (*radius_x, *radius_y),
        (point(4000.0, 0.0), point(0.0, 4000.0))
    );
    assert_eq!(*focus, point(4000.0, 5000.0));
    assert_eq!(*spread, Spread::Pad);
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

#[test]
fn a_skewed_linear_gradient_keeps_its_offsets_on_the_page() {
    // A gradient along x, skewed by its own transform: its offset is still
    // the x of the gradient's space, so on the page it changes square to the
    // lines x = constant there, which the skew tilts.
    let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <defs>
            <linearGradient id="l" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="10" y2="0" gradientTransform="skewX(45)">
                <stop offset="0" stop-color="#000000"/>
                <stop offset="1" stop-color="#ffffff"/>
            </linearGradient>
        </defs>
        <rect width="10" height="10" fill="url(#l)"/>
    </svg>"##;
    let scene = svg_scene(text, 0, 0, 10000, 10000);
    let shapes = shapes(&element_group(&scene).items);
    let Some(Paint::Axial { start, end, .. }) = &shapes[0].fill else {
        panic!("an axial paint");
    };
    // The gradient's (u, v) is the page's (x - y, y) in user units: offset
    // u / 10, which grows fastest along (1, -1), and is 1 at (5, -5) from
    // the origin, in millimetres.
    assert_eq!(*start, point(0.0, 0.0));
    assert_eq!(*end, point(5000.0, -5000.0));
}

#[test]
fn a_placed_svg_s_outlines_scale_evenly_or_become_filled_shapes() {
    let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <path d="M1 1 L9 1 L9 9" fill="none" stroke="#000" stroke-width="2"
              stroke-dasharray="1 2 3" stroke-dashoffset="1" stroke-miterlimit="2.5"
              stroke-linejoin="round" stroke-linecap="square"/>
        <path d="M1 5 L9 5" fill="none" stroke="#000" transform="scale(1 0.5)"/>
        <path d="M1 1 L5 5" fill="none" stroke="#000" transform="rotate(30 5 5)"/>
    </svg>"##;
    let scene = svg_scene(text, 0, 0, 20000, 20000);
    let shapes = shapes(&element_group(&scene).items);
    assert_eq!(shapes.len(), 3);
    let stroke = shapes[0].stroke.as_ref().unwrap();
    // 2000 micrometres to a user unit.
    assert_eq!(stroke.width, 4000.0);
    // An odd list is repeated, as SVG says.
    assert_eq!(
        stroke.dash,
        [2000.0, 4000.0, 6000.0, 2000.0, 4000.0, 6000.0]
    );
    assert_eq!(stroke.dash_offset, 2000.0);
    assert_eq!(stroke.miter_limit, 2.5);
    assert_eq!(
        (stroke.cap, stroke.join),
        (
            mb_studio_render::scene::Cap::Square,
            mb_studio_render::scene::Join::Round
        )
    );
    // Squashed: the outline is the filled shape it covers.
    assert!(shapes[1].stroke.is_none());
    assert!(matches!(shapes[1].fill, Some(Paint::Solid { .. })));
    assert!(commands(shapes[1]).len() > 2);
    // Turned: still an outline, its width scaled.
    assert_eq!(shapes[2].stroke.as_ref().unwrap().width, 2000.0);
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

#[test]
fn a_placed_svg_s_clip_paths_become_clips() {
    let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <defs>
            <clipPath id="one"><rect width="5" height="5"/></clipPath>
            <clipPath id="two" clip-rule="evenodd">
                <rect width="2" height="2"/>
                <rect x="4" width="2" height="2" clip-rule="evenodd"/>
            </clipPath>
            <clipPath id="inner" clip-path="url(#one)"><circle cx="5" cy="5" r="5"/></clipPath>
        </defs>
        <rect width="10" height="10" clip-path="url(#one)"/>
        <rect width="10" height="10" clip-path="url(#two)"/>
        <rect width="10" height="10" clip-path="url(#inner)"/>
    </svg>"##;
    let scene = svg_scene(text, 0, 0, 10000, 10000);
    let group = element_group(&scene);
    let clips: Vec<&Clip> = group
        .items
        .iter()
        .map(|item| match item {
            Item::Group(Group {
                clip: Some(clip),
                opacity: None,
                ..
            }) => clip,
            other => panic!("a clipped group: {other:?}"),
        })
        .collect();
    assert!(
        matches!(clips[0], Clip::Path { commands, .. } if commands[0] == PathCommand::MoveTo(point(0.0, 0.0)))
    );
    let Clip::Union { clips: shapes } = clips[1] else {
        panic!("a union: {:?}", clips[1]);
    };
    assert_eq!(shapes.len(), 2);
    assert!(matches!(
        shapes[1],
        Clip::Path {
            fill_rule: mb_studio_render::scene::FillRule::Evenodd,
            ..
        }
    ));
    let Clip::Intersection { clips: both } = clips[2] else {
        panic!("an intersection: {:?}", clips[2]);
    };
    assert!(matches!(both[0], Clip::Path { .. }) && matches!(both[1], Clip::Path { .. }));
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

#[test]
fn what_a_placed_svg_cannot_draw_as_vectors_is_left_out_and_reported() {
    let text = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
        <defs>
            <filter id="blur"><feGaussianBlur stdDeviation="1"/></filter>
            <mask id="m"><rect width="5" height="5" fill="#fff"/></mask>
            <pattern id="p" width="2" height="2" patternUnits="userSpaceOnUse"><rect width="1" height="1"/></pattern>
        </defs>
        <text x="1" y="5">Hello</text>
        <rect width="3" height="3" filter="url(#blur)"/>
        <rect width="4" height="4" mask="url(#m)"/>
        <rect width="5" height="5" style="mix-blend-mode: multiply"/>
        <rect width="6" height="6" fill="url(#p)" stroke="#000"/>
    </svg>"##;
    let scene = svg_scene(text, 0, 0, 10000, 10000);
    let parts: Vec<SvgPart> = scene.left_out.iter().map(|left| left.part).collect();
    assert_eq!(
        parts,
        [
            SvgPart::Text,
            SvgPart::Filter,
            SvgPart::Mask,
            SvgPart::BlendMode,
            SvgPart::Pattern
        ]
    );
    assert!(scene.left_out.iter().all(|left| left.element == 0));
    // The content of each is drawn: the four rectangles, the last with its
    // outline alone.
    fn count(items: &[Item]) -> usize {
        items
            .iter()
            .map(|item| match item {
                Item::Shape(_) => 1,
                Item::Group(group) => count(&group.items),
                _ => 0,
            })
            .sum()
    }
    assert_eq!(count(&element_group(&scene).items), 4);
    let json: Value = serde_json::from_str(&scene.to_json()).unwrap();
    assert_eq!(json["leftOut"][0], json!({"element": 0, "part": "text"}));
    assert_eq!(
        json["leftOut"][3],
        json!({"element": 0, "part": "blendMode"})
    );
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
    assert_eq!(
        scene.left_out[0],
        LeftOut {
            element: 0,
            part: SvgPart::Text
        }
    );
}

#[test]
fn a_placed_svg_that_refers_outside_itself_is_refused_and_reads_no_file() {
    for text in [
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image xlink:href="https://example.com/a.png" width="10" height="10"/></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image href='file:///etc/hostname' width="10" height="10"/></svg>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" style="fill: url(http://example.com/p.svg#g)"/></svg>"#,
    ] {
        let bytes = text.as_bytes();
        let document = make_document(
            json!([svg_element(&sha256_hex(bytes), 0, 0, 10000, 10000)]),
            vec![resource(bytes, "image/svg+xml")],
        );
        let refused = error(&document);
        assert_eq!(refused.code, SceneErrorCode::Resource, "{text}");
        assert_eq!(refused.element, Some(0));
    }
    // An SVG that does not parse.
    let bytes = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect".to_vec();
    let document = make_document(
        json!([svg_element(&sha256_hex(&bytes), 0, 0, 10000, 10000)]),
        vec![resource(&bytes, "image/svg+xml")],
    );
    assert_eq!(error(&document).code, SceneErrorCode::Resource);
}

#[test]
fn an_image_a_placed_svg_embeds_is_an_image_whose_bytes_the_scene_holds() {
    let embedded = png(4, 2, |x, _| [0, 0, 255, if x == 0 { 0 } else { 255 }]);
    let data = base64::engine::general_purpose::STANDARD.encode(&embedded);
    let gif = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <image x="1" y="2" width="4" height="2" href="data:image/png;base64,{data}"/>
            <image width="4" height="2" transform="rotate(90 5 5)" href="data:image/png;base64,{data}"/>
            <image width="1" height="1" href="data:image/gif;base64,{gif}"/>
        </svg>"#
    );
    let scene = svg_scene(&text, 0, 0, 10000, 10000);
    let hash = sha256_hex(&embedded);
    assert_eq!(scene.embedded.len(), 1);
    assert_eq!(scene.embedded[0].sha256, hash);
    assert_eq!(scene.embedded[0].media_type, "image/png");
    assert_eq!(
        scene.left_out,
        [LeftOut {
            element: 0,
            part: SvgPart::Image
        }]
    );
    let group = element_group(&scene);
    let Item::Image(upright) = &group.items[0] else {
        panic!("an image: {:?}", group.items[0]);
    };
    assert_eq!(upright.resource, hash);
    assert_eq!(upright.fit, Fit::Stretch);
    assert_eq!(upright.source, rect(0.0, 0.0, 4.0, 2.0));
    assert_eq!(upright.target, rect(1000.0, 2000.0, 4000.0, 2000.0));
    // Turned: its own rectangle, which a matrix of ratios turns.
    let Item::Group(turned) = &group.items[1] else {
        panic!("a group: {:?}", group.items[1]);
    };
    let Some(Transform::Matrix { a, b, c, d, e, f }) = turned.transform else {
        panic!("a matrix: {:?}", turned.transform);
    };
    assert_eq!((a, b, c, d), (0.0, 1.0, -1.0, 0.0));
    assert_eq!((e, f), (10000.0, 0.0));
    let [Item::Image(inside)] = turned.items.as_slice() else {
        panic!("an image: {:?}", turned.items);
    };
    assert_eq!(inside.target, rect(0.0, 0.0, 4000.0, 2000.0));
    // A backend decodes it from the scene, once.
    let document = make_document(json!([]), Vec::new());
    let mut cache = ImageCache::new();
    for image in every_image(&scene.items) {
        let decoded = cache
            .image(&image.resource, &scene, &document, None)
            .unwrap();
        assert_eq!(&decoded.rgba[..4], &[0, 0, 255, 0]);
    }
    assert_eq!(cache.decodes(), 1);
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
}

#[test]
fn an_svg_a_placed_svg_embeds_is_drawn_from_its_own_tree() {
    let inner = r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="1" height="1"/><text>Hi</text></svg>"#;
    let data = base64::engine::general_purpose::STANDARD.encode(inner);
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image x="2" y="2" width="4" height="4" href="data:image/svg+xml;base64,{data}"/></svg>"#
    );
    let scene = svg_scene(&text, 0, 0, 10000, 10000);
    assert!(every_image(&scene.items).is_empty());
    let shapes = shapes(&element_group(&scene).items);
    // Its 1 by 1 square, of its 2 by 2, in a 4 by 4 box at 2, 2.
    assert_eq!(
        commands(shapes[0])[0],
        PathCommand::MoveTo(point(2000.0, 2000.0))
    );
    assert_eq!(
        commands(shapes[0])[1],
        PathCommand::LineTo(point(4000.0, 2000.0))
    );
    assert_eq!(
        scene.left_out,
        [LeftOut {
            element: 0,
            part: SvgPart::Text
        }]
    );
}

#[test]
fn a_page_s_placed_svgs_draw_a_bounded_number_of_path_commands() {
    // One path of 1,000 segments, used 1,001 times: over 1,000,000 commands.
    let mut path = String::from("M0 0");
    for index in 0..1000 {
        path.push_str(&format!(" L{} {}", index % 10, index % 7));
    }
    let mut text = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><defs><path id="p" d="{path}" fill="none" stroke="#000"/></defs>"##
    );
    for _ in 0..1001 {
        text.push_str(r##"<use xlink:href="#p"/>"##);
    }
    text.push_str("</svg>");
    let bytes = text.as_bytes();
    let document = make_document(
        json!([svg_element(&sha256_hex(bytes), 0, 0, 10000, 10000)]),
        vec![resource(bytes, "image/svg+xml")],
    );
    assert_eq!(error(&document).code, SceneErrorCode::Limit);
}

#[test]
fn a_placed_svg_s_resource_must_be_an_svg() {
    // Which `validate` checks, but the scene does not rely on.
    let bytes = png(2, 2, |_, _| [0, 0, 0, 255]);
    let document = unvalidated(
        json!([svg_element(&sha256_hex(&bytes), 0, 0, 10000, 10000)]),
        vec![resource(&bytes, "image/png")],
    );
    assert_eq!(error(&document).code, SceneErrorCode::Resource);
}

#[test]
fn a_placed_svg_nests_at_most_32_deep_and_reads_back_from_its_json_form() {
    let nested = |depth: usize| {
        let mut text =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#);
        text.push_str(&r#"<g opacity="0.9">"#.repeat(depth));
        text.push_str(r#"<rect width="1" height="1"/><rect x="2" width="1" height="1"/>"#);
        text.push_str(&"</g>".repeat(depth));
        text.push_str("</svg>");
        let bytes = text.into_bytes();
        make_document(
            json!([svg_element(&sha256_hex(&bytes), 0, 0, 10000, 10000)]),
            vec![resource(&bytes, "image/svg+xml")],
        )
    };
    assert_eq!(MAX_SVG_NESTING, 32);
    let scene = scene(&nested(32));
    let mut depth = 0;
    let mut items = &element_group(&scene).items;
    while let [Item::Group(group)] = items.as_slice() {
        assert_eq!(group.opacity, Some(900));
        depth += 1;
        items = &group.items;
    }
    assert_eq!((depth, items.len()), (32, 2));
    assert_eq!(PageScene::from_json(&scene.to_json()).unwrap(), scene);
    assert_eq!(error(&nested(33)).code, SceneErrorCode::Limit);
}

/// The path from the folder `from` to `to`, both absolute: `..` for each of
/// `from`'s folders that `to` does not share, then the rest of `to`.
fn relative_path(from: &Path, to: &Path) -> PathBuf {
    let from: Vec<Component<'_>> = from.components().collect();
    let to: Vec<Component<'_>> = to.components().collect();
    let shared = from
        .iter()
        .zip(&to)
        .take_while(|(left, right)| left == right)
        .count();
    let mut path = PathBuf::new();
    for _ in shared..from.len() {
        path.push("..");
    }
    for component in &to[shared..] {
        path.push(component);
    }
    path
}

/// usvg's own resolver reads an `<image>` whose reference is a path from the
/// file system, absolute or from the working folder, if the file is an
/// image. The scene's, v5's `svg_options::safe_svg_options`, reads none: a
/// real PNG on disk, named both ways, by `href` and by `xlink:href`, adds no
/// image and no embedded bytes.
#[test]
fn an_image_a_placed_svg_names_by_a_path_is_never_read() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("scene-media");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("on-disk.png");
    std::fs::write(&file, png(4, 2, |_, _| [0, 0, 0, 255])).unwrap();
    let absolute = file.canonicalize().unwrap();
    let working = std::env::current_dir().unwrap().canonicalize().unwrap();
    let relative = relative_path(&working, &absolute);
    // Both name the file from where the test runs, as usvg's resolver
    // would read them.
    assert!(absolute.is_absolute() && relative.is_relative());
    assert_eq!(
        std::fs::read(&relative).unwrap(),
        std::fs::read(&absolute).unwrap()
    );
    for path in [&absolute, &relative] {
        let href = path.to_str().unwrap();
        assert!(!href.contains(['&', '<', '"']), "{href}");
        let text = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><image href="{href}" width="4" height="2"/><image xlink:href="{href}" x="5" width="4" height="2"/><rect width="1" height="1"/></svg>"#
        );
        let scene = svg_scene(&text, 0, 0, 10000, 10000);
        assert!(every_image(&scene.items).is_empty(), "{href}");
        assert!(scene.embedded.is_empty(), "{href}");
        assert_eq!(shapes(&element_group(&scene).items).len(), 1, "{href}");
    }
}
