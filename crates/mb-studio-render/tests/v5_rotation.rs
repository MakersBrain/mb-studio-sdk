// SPDX-License-Identifier: AGPL-3.0-or-later
//! Story E3-21b, task 6 (decision 17 of the E3 stories): the v5 renderer
//! draws a rotated element whole. It used to draw a rotated part on a layer
//! the size of the canvas and turn that layer onto the canvas, so whatever its
//! unrotated placement held beyond the canvas was lost before it was turned: a
//! diagonal line held flat in a box of no height (story E3-52) lost the end
//! nearest the label's left or right edge. It also turned only the square of
//! the box's own diagonal, which cut the ends of a wide stroke. The layer now
//! holds every dot of the part's unrotated ink that can turn onto the canvas,
//! stroke and brush included, and is no larger than that.

use base64::Engine as _;
use mb_studio_render::model::{Container, DocumentLimits, validate_value};
use mb_studio_render::project::{ProjectOptions, project_page};
use mb_studio_render::v5::limits::ProcessingLimits;
use mb_studio_render::v5::raster::MonoRaster;
use mb_studio_render::v5::{Document, export, render};
use serde_json::json;
use sha2::{Digest, Sha256};

/// A v5 label `width` by `height` micrometres at `dpi`, with `elements` and
/// `resources` (JSON lists without their brackets).
fn label(width: i64, height: i64, dpi: u16, elements: &[String], resources: &str) -> Document {
    Document::from_json(&format!(
        r#"{{"version":5,"name":"rotation","media":{{"width":{width},"height":{height},"unit":"micrometre","dpi":{dpi},"orientation":"landscape","printableBounds":{{"x":0,"y":0,"width":{width},"height":{height}}},"shape":"rectangle"}},"coordinateSystem":{{"unit":"micrometre","origin":"top-left","rounding":"half-away-from-zero"}},"elements":[{}],"resources":[{resources}],"fields":[],"extensions":{{}}}}"#,
        elements.join(",")
    ))
    .unwrap()
}

fn print(document: &Document) -> MonoRaster {
    render::render(document, Default::default()).unwrap()
}

fn black(raster: &MonoRaster) -> usize {
    raster.pixels.iter().filter(|&&pixel| pixel == 1).count()
}

/// The first and last inked column and row, inclusive.
fn ink(raster: &MonoRaster) -> Option<(u32, u32, u32, u32)> {
    let mut found: Option<(u32, u32, u32, u32)> = None;
    for y in 0..raster.height {
        for x in 0..raster.width {
            if raster.pixels[(y * raster.width + x) as usize] == 1 {
                found = Some(match found {
                    None => (x, y, x, y),
                    Some((left, top, right, bottom)) => {
                        (left.min(x), top.min(y), right.max(x), bottom.max(y))
                    }
                });
            }
        }
    }
    found
}

/// The `width` by `height` dots of `raster` from (`x`, `y`).
fn crop(raster: &MonoRaster, x: u32, y: u32, width: u32, height: u32) -> MonoRaster {
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for row in y..y + height {
        let start = (row * raster.width + x) as usize;
        pixels.extend_from_slice(&raster.pixels[start..start + width as usize]);
    }
    MonoRaster {
        width,
        height,
        pixels,
    }
}

/// The dots where `a` and `b`, of one size, differ, at most ten of them.
fn differences(a: &MonoRaster, b: &MonoRaster) -> Vec<(u32, u32, u8)> {
    assert_eq!((a.width, a.height), (b.width, b.height));
    (0..a.height)
        .flat_map(|y| (0..a.width).map(move |x| (x, y)))
        .filter_map(|(x, y)| {
            let index = (y * a.width + x) as usize;
            (a.pixels[index] != b.pixels[index]).then_some((x, y, a.pixels[index]))
        })
        .take(10)
        .collect()
}

/// The review line of story E3-52: a solid line 0.3 mm wide across a 12 by
/// 12 mm box at (2, 2) mm, which v5 drew along the box's diagonal, as the
/// editor writes it since E3-52 and the converter converts it: a box of no
/// height along that diagonal, 16.970 mm long and turned 45 degrees about the
/// same centre, (8, 8) mm. Its flat form starts 0.485 mm, 4 dots, left of the
/// label.
fn review_line_v6() -> serde_json::Value {
    json!({
        "format": "makersbrain.studio",
        "version": 6,
        "id": "review-line",
        "title": "Review line",
        "createdAt": "2026-12-29T00:00:00Z",
        "modifiedAt": "2026-12-29T00:00:00Z",
        "display": { "unit": "mm" },
        "outputs": [{
            "id": "o-m110",
            "name": "M110 50 x 30",
            "kind": "thermal",
            "colour": { "space": "mono" },
            "dpi": 203,
            "raster": { "dither": "threshold", "threshold": 128 },
            "media": { "preset": "50x30" },
            "printer": { "model": "m110" }
        }],
        "pages": [{
            "id": "p1",
            "size": { "width": 50000, "height": 30000 },
            "elements": [{
                "id": "line",
                "type": "line",
                "transform": {
                    "x": -485, "y": 7999, "width": 16970, "height": 2, "rotation": 45000
                },
                "stroke": { "paint": { "type": "solid", "color": "#000000" }, "width": 300 }
            }]
        }]
    })
}

/// The review line written as v5, its box `x` micrometres from the left.
fn review_line_v5(x: i64) -> Document {
    label(
        50_000,
        30_000,
        203,
        &[format!(
            r#"{{"type":"line","id":"line","transform":{{"x":{x},"y":7999,"width":16970,"height":2,"rotationMillidegrees":45000}},"zOrder":0,"strokeWidth":300}}"#
        )],
        "",
    )
}

/// E3-21b's acceptance: the review line prints whole, with its top-left end
/// where the canvas shows it. At 203 dpi its first row, row 15, starts at dot
/// 15, (1.876, 1.876) mm; cut, its first row was row 19, from dot 19. It
/// prints the 390 dots story E3-52 recorded for it, the same dots as 1 mm to
/// the right, 8 dots on, where the label's edge never reached it; cut, it
/// printed 374. v5 draws a 0.3 mm line with a square brush 3 dots wide, which
/// reaches one dot further left in the row below, so the ink's bounds, which
/// the measure reports, start at (1.751, 1.876) mm, 8 dots left of the moved
/// line's (2.752, 1.876) mm; cut, they started at (2.252, 2.377) mm.
#[test]
fn the_review_line_prints_its_top_left_end_where_the_canvas_shows_it() {
    let studio = validate_value(
        review_line_v6(),
        Container::Flat,
        &DocumentLimits::default(),
    )
    .unwrap_or_else(|errors| panic!("{errors:?}"));
    let options = ProjectOptions {
        dpi: None,
        thermal: true,
        store: None,
    };
    let projected = project_page(&studio, "p1", "o-m110", &options).unwrap();
    let written = review_line_v5(-485);
    let from_v6 = render::render(&projected, render::options_for_document(&projected)).unwrap();
    let from_v5 = print(&written);
    assert_eq!(from_v6, from_v5, "the projection draws the line v5 draws");
    let dot = |x: u32, y: u32| from_v5.pixels[(y * from_v5.width + x) as usize];
    let first_row = (0..from_v5.height)
        .find(|&y| (0..from_v5.width).any(|x| dot(x, y) == 1))
        .unwrap();
    let first_dot = (0..from_v5.width).find(|&x| dot(x, first_row) == 1);
    assert_eq!(
        (first_dot, first_row),
        (Some(15), 15),
        "top-left end, in dots"
    );
    assert_eq!(
        ink(&from_v5),
        Some((14, 15, 112, 113)),
        "ink bounds, in dots"
    );
    assert_eq!(black(&from_v5), 390);
    // 1 mm to the right the line prints the same dots, 8 dots on.
    let moved = print(&review_line_v5(515));
    assert_eq!(black(&moved), 390);
    for y in 0..from_v5.height {
        for x in 0..from_v5.width - 8 {
            assert_eq!(dot(x, y), moved.pixels[(y * moved.width + x + 8) as usize]);
        }
    }
    // The measure draws as the print does.
    let measured = render::measure_with_limits(&written, &ProcessingLimits::default())
        .unwrap()
        .content_bounds
        .unwrap();
    assert_eq!((measured.x, measured.y), (1751, 1876));
    let measured = render::measure_with_limits(&review_line_v5(515), &ProcessingLimits::default())
        .unwrap()
        .content_bounds
        .unwrap();
    assert_eq!((measured.x, measured.y), (2752, 1876));
}

/// Elements of each kind, as a box of `width` by `height` micrometres turned
/// by `rotation` millidegrees about its centre (`cx`, `cy`).
fn kinds(cx: i64, cy: i64, rotation: i32) -> Vec<(&'static str, String)> {
    let at = |width: i64, height: i64| {
        format!(
            r#""transform":{{"x":{},"y":{},"width":{width},"height":{height},"rotationMillidegrees":{rotation}}},"zOrder":0"#,
            cx - width / 2,
            cy - height / 2
        )
    };
    vec![
        (
            "line",
            format!(
                r#"{{"type":"line","id":"e",{},"strokeWidth":500}}"#,
                at(16_000, 100)
            ),
        ),
        (
            "wide line",
            format!(
                r#"{{"type":"line","id":"e",{},"strokeWidth":1500}}"#,
                at(16_000, 100)
            ),
        ),
        (
            "diagonal line",
            format!(
                r#"{{"type":"line","id":"e",{},"strokeWidth":300}}"#,
                at(12_000, 8_000)
            ),
        ),
        (
            "rectangle with a wide outline",
            format!(
                r#"{{"type":"rectangle","id":"e",{},"strokeWidth":1500,"fill":false}}"#,
                at(16_000, 6_000)
            ),
        ),
        (
            "filled rectangle",
            format!(
                r#"{{"type":"rectangle","id":"e",{},"strokeWidth":0,"fill":true}}"#,
                at(16_000, 6_000)
            ),
        ),
        (
            "ellipse",
            format!(
                r#"{{"type":"ellipse","id":"e",{},"strokeWidth":800,"fill":false}}"#,
                at(16_000, 6_000)
            ),
        ),
        (
            "triangle with a wide outline",
            format!(
                r#"{{"type":"triangle","id":"e",{},"strokeWidth":1200,"fill":false}}"#,
                at(16_000, 6_000)
            ),
        ),
        (
            "text",
            format!(
                r#"{{"type":"text","id":"e",{},"text":"HELLO E3","fontSize":2400,"horizontalAlign":"center","verticalAlign":"middle","overflow":"clip"}}"#,
                at(16_000, 4_000)
            ),
        ),
        (
            "auto-height text",
            format!(
                r#"{{"type":"text","id":"e",{},"text":"MORE TEXT THAN ITS BOX","fontSize":2400,"horizontalAlign":"left","verticalAlign":"top","overflow":"auto-height"}}"#,
                at(16_000, 3_000)
            ),
        ),
        (
            "barcode",
            format!(
                r#"{{"type":"barcode","id":"e",{},"data":"E3-21B","symbology":"code128","humanReadable":true}}"#,
                at(16_000, 6_000)
            ),
        ),
        (
            "QR code",
            format!(
                r#"{{"type":"qr-code","id":"e",{},"data":"makersbrain:e3-21b","errorCorrection":"M"}}"#,
                at(8_000, 8_000)
            ),
        ),
        (
            "image",
            format!(
                r#"{{"type":"image","id":"e",{},"resource":"checks"}}"#,
                at(16_000, 6_000)
            ),
        ),
    ]
}

/// A PNG of 8 by 4 black and white checks, as an image resource `checks`.
fn checks() -> String {
    let mut raster = MonoRaster {
        width: 8,
        height: 4,
        pixels: vec![0; 32],
    };
    for (index, pixel) in raster.pixels.iter_mut().enumerate() {
        *pixel = u8::from((index % 8 + index / 8) % 2 == 0);
    }
    let png = export::png(&raster, 254).unwrap();
    format!(
        r#"{{"id":"checks","mediaType":"image/png","sha256":"{:x}","dataBase64":"{}"}}"#,
        Sha256::digest(&png),
        base64::engine::general_purpose::STANDARD.encode(&png)
    )
}

/// Each kind of element, turned 30, 90, 135 and 300 degrees, with its centre
/// on each edge of a 30 by 20 mm label, prints what the same element prints on
/// a label 10 mm larger on every side, cut back to the first label: nothing of
/// its unrotated placement is lost at the label's edge before it is turned. At
/// 254 dpi 10 mm is 100 dots, so the larger label holds the same dots.
#[test]
fn a_turned_element_on_an_edge_prints_as_on_a_larger_label() {
    const MARGIN: i64 = 10_000;
    let resources = checks();
    let (width, height) = (30_000, 20_000);
    let edges = [
        ("left", 0, 10_000),
        ("right", width, 10_000),
        ("top", 15_000, 0),
        ("bottom", 15_000, height),
    ];
    for rotation in [30_000, 90_000, 135_000, 300_000] {
        for (edge, cx, cy) in edges {
            let small = kinds(cx, cy, rotation);
            let large = kinds(cx + MARGIN, cy + MARGIN, rotation);
            for ((kind, element), (_, shifted)) in small.into_iter().zip(large) {
                let case = format!("{kind} turned {rotation} on the {edge} edge");
                let printed = print(&label(width, height, 254, &[element], &resources));
                let whole = print(&label(
                    width + 2 * MARGIN,
                    height + 2 * MARGIN,
                    254,
                    &[shifted],
                    &resources,
                ));
                let cut = crop(&whole, 100, 100, printed.width, printed.height);
                assert!(black(&printed) > 0, "{case} prints");
                assert!(
                    black(&whole) > black(&cut),
                    "{case} reaches past the label's edge"
                );
                assert_eq!(differences(&printed, &cut), [], "{case}");
            }
        }
    }
}

/// A turn by a right angle moves each dot onto one dot, so an element turned
/// 90, 180 or 270 degrees in the middle of a label prints as many dots as
/// unturned. The ends of a wide line's stroke, the corners of a wide outline
/// and the outline of a box narrower than it reach past the square of the
/// box's own diagonal, which was all that was turned: they are turned too.
/// So is what overflows its box within that square: auto-height text running
/// on below its box, and a barcode or QR code wider than its box.
#[test]
fn a_wide_stroke_turned_a_right_angle_keeps_every_dot() {
    let keeps_its_dots = |kind: &str, element: &str| {
        let flat = black(&print(&label(50_000, 50_000, 254, &[element.into()], "")));
        assert!(flat > 0, "{kind}");
        for rotation in [90_000, 180_000, 270_000] {
            let turned = element.replace(
                r#""rotationMillidegrees":0"#,
                &format!(r#""rotationMillidegrees":{rotation}"#),
            );
            assert_eq!(
                black(&print(&label(50_000, 50_000, 254, &[turned], ""))),
                flat,
                "{kind} turned {rotation}"
            );
        }
    };
    for (kind, element) in kinds(25_000, 25_000, 0).into_iter().filter(|(kind, _)| {
        [
            "wide line",
            "rectangle with a wide outline",
            "triangle with a wide outline",
        ]
        .contains(kind)
    }) {
        keeps_its_dots(kind, &element);
    }
    let at = |width: i64, height: i64| {
        format!(
            r#""transform":{{"x":{},"y":{},"width":{width},"height":{height},"rotationMillidegrees":0}},"zOrder":0"#,
            25_000 - width / 2,
            25_000 - height / 2
        )
    };
    for (kind, element) in [
        // A rectangle whose outline is wider than the box is high draws its rings past it.
        (
            "narrow rectangle",
            format!(
                r#"{{"type":"rectangle","id":"e",{},"strokeWidth":2500,"fill":false}}"#,
                at(10_000, 1_000)
            ),
        ),
        // Lines of 2.4 mm type run on below a 16 by 6 mm box to the square's last rows.
        (
            "auto-height text",
            format!(
                r#"{{"type":"text","id":"e",{},"text":"AUTO HEIGHT TEXT RUNS ON","fontSize":2400,"horizontalAlign":"left","verticalAlign":"top","overflow":"auto-height"}}"#,
                at(16_000, 6_000)
            ),
        ),
        // A barcode's modules, a dot each, are far wider than a 3 mm box, and reach the
        // square's last rows.
        (
            "narrow barcode",
            format!(
                r#"{{"type":"barcode","id":"e",{},"data":"E3-21B-REVIEW","symbology":"code128","humanReadable":false}}"#,
                at(3_000, 17_000)
            ),
        ),
        // A QR code's 37 modules, a dot each, are wider and taller than a 1.5 by 3 mm box,
        // and reach the square's last rows.
        (
            "narrow QR code",
            format!(
                r#"{{"type":"qr-code","id":"e",{},"data":"makersbrain:e3-21b-review-0123456789-abcdefghij-klmnopqrst-uvwxyz0123","errorCorrection":"M","quietZone":0}}"#,
                at(1_500, 3_000)
            ),
        ),
    ] {
        keeps_its_dots(kind, &element);
    }
}

/// The layer holds only what can turn onto the label, so an element far
/// larger than the label is drawn on a layer no larger than the label turned
/// back: a 10 m line and a 10 m bar across a 30 by 20 mm label print within
/// the two canvases' pixels every render counts and 10,000 more, where the
/// layer of the label's size counted a third canvas. The layer counts in the
/// total, to the dot, and a layer of more pixels than the limits allow a canvas
/// is refused as too large, as the canvas is.
#[test]
fn a_huge_turned_element_draws_on_a_layer_no_larger_than_the_label_turned_back() {
    let canvas = 300 * 200;
    let tight = ProcessingLimits {
        max_total_pixels: 2 * canvas + 10_000,
        ..ProcessingLimits::default()
    };
    for element in [
        r#"{"type":"line","id":"e","transform":{"x":-4985000,"y":10000,"width":10000000,"height":100,"rotationMillidegrees":30000},"zOrder":0,"strokeWidth":500}"#,
        r#"{"type":"rectangle","id":"e","transform":{"x":-4985000,"y":9000,"width":10000000,"height":2000,"rotationMillidegrees":150000},"zOrder":0,"strokeWidth":0,"fill":true}"#,
    ] {
        let document = label(30_000, 20_000, 254, &[element.into()], "");
        let printed = render::render_with_limits(&document, Default::default(), &tight).unwrap();
        assert_eq!(printed, print(&document));
        assert!(black(&printed) > 0);
    }
    // A part whose square misses the label is drawn on a one-dot layer: a 20 mm square 1 m
    // below the label, turned 45 degrees, prints nothing within the same total, where the
    // window between the label and its square, turned back, would not fit.
    let below = r#"{"type":"rectangle","id":"e","transform":{"x":5000,"y":1000000,"width":20000,"height":20000,"rotationMillidegrees":45000},"zOrder":0,"strokeWidth":0,"fill":true}"#;
    let document = label(30_000, 20_000, 254, &[below.into()], "");
    let printed = render::render_with_limits(&document, Default::default(), &tight).unwrap();
    assert_eq!(black(&printed), 0);
    // A filled square turned 45 degrees over the whole label reaches every dot of it; the
    // label's dots turned back span 353 by 353 dots, more than the 300 by 200 of a canvas.
    let square = r#"{"type":"rectangle","id":"e","transform":{"x":-35000,"y":-40000,"width":100000,"height":100000,"rotationMillidegrees":45000},"zOrder":0,"strokeWidth":0,"fill":true}"#;
    let document = label(30_000, 20_000, 254, &[square.into()], "");
    assert_eq!(black(&print(&document)), canvas as usize);
    let layer = 353 * 353;
    let total = |max_total_pixels| ProcessingLimits {
        max_total_pixels,
        ..ProcessingLimits::default()
    };
    assert!(matches!(
        render::render_with_limits(
            &document,
            Default::default(),
            &total(2 * canvas + layer - 1)
        ),
        Err(render::RenderError::TooLarge)
    ));
    let printed =
        render::render_with_limits(&document, Default::default(), &total(2 * canvas + layer))
            .unwrap();
    assert_eq!(black(&printed), canvas as usize);
    let canvas_only = ProcessingLimits {
        max_canvas_pixels: canvas,
        ..ProcessingLimits::default()
    };
    assert!(matches!(
        render::render_with_limits(&document, Default::default(), &canvas_only),
        Err(render::RenderError::TooLarge)
    ));
}

/// A turned part that cannot reach the label is still drawn, so it is refused
/// as an unturned one is, and prints nothing when it can be drawn, also when
/// the square it is turned onto reaches the label and its ink does not; and a
/// turned text's glyphs may have as many pixels as the label, not only as its
/// smaller layer.
#[test]
fn a_turned_part_is_refused_and_measured_as_before() {
    // A thin bar right of a 69 by 32 mm label: the square of its diagonal reaches 13 mm
    // into the label, but none of the label's dots turned back meets its ink.
    let beside = r#"{"type":"rectangle","id":"e","transform":{"x":75654,"y":0,"width":265,"height":25891,"rotationMillidegrees":203396},"zOrder":0,"strokeWidth":0,"fill":true}"#;
    let printed = print(&label(69_028, 31_726, 254, &[beside.into()], ""));
    assert_eq!(black(&printed), 0);
    for rotation in [0, 30_000] {
        let off = format!(
            r#"{{"type":"barcode","id":"e","transform":{{"x":900000,"y":900000,"width":16000,"height":6000,"rotationMillidegrees":{rotation}}},"zOrder":0,"data":"0000","symbology":"ean13"}}"#
        );
        assert!(
            matches!(
                render::render(&label(30_000, 20_000, 254, &[off], ""), Default::default()),
                Err(render::RenderError::Barcode(_))
            ),
            "rotation {rotation}"
        );
        // 8 mm type in a 2 by 2 mm box: each glyph is far larger than the box, and smaller
        // than the label.
        let large = format!(
            r#"{{"type":"text","id":"e","transform":{{"x":14000,"y":9000,"width":2000,"height":2000,"rotationMillidegrees":{rotation}}},"zOrder":0,"text":"H","fontSize":8000,"horizontalAlign":"left","verticalAlign":"top","overflow":"clip"}}"#
        );
        let printed = print(&label(30_000, 20_000, 254, &[large], ""));
        assert!(black(&printed) > 0, "rotation {rotation}");
        // 3 m type: a glyph of more pixels than the label.
        let huge = format!(
            r#"{{"type":"text","id":"e","transform":{{"x":14000,"y":9000,"width":2000,"height":2000,"rotationMillidegrees":{rotation}}},"zOrder":0,"text":"H","fontSize":3000000,"horizontalAlign":"left","verticalAlign":"top","overflow":"clip"}}"#
        );
        assert!(
            matches!(
                render::render(&label(30_000, 20_000, 254, &[huge], ""), Default::default()),
                Err(render::RenderError::TooLarge)
            ),
            "rotation {rotation}"
        );
    }
    // The measure reaches as low as the turned stroke: a wide line turned upright at the
    // bottom of the label measures to the end of its stroke.
    let upright = r#"{"type":"line","id":"e","transform":{"x":7000,"y":19950,"width":16000,"height":100,"rotationMillidegrees":90000},"zOrder":0,"strokeWidth":1500}"#;
    let document = label(30_000, 20_000, 254, &[upright.into()], "");
    let bounds = render::measure_with_limits(&document, &ProcessingLimits::default())
        .unwrap()
        .content_bounds
        .unwrap();
    let flat = r#"{"type":"line","id":"e","transform":{"x":14950,"y":12000,"width":100,"height":16000},"zOrder":0,"strokeWidth":1500}"#;
    let reference = render::measure_with_limits(
        &label(30_000, 20_000, 254, &[flat.into()], ""),
        &ProcessingLimits::default(),
    )
    .unwrap()
    .content_bounds
    .unwrap();
    assert_eq!(bounds.y + bounds.height, reference.y + reference.height);
    // The measure's canvas holds the last row of the square a part is turned onto: a QR code
    // wider and taller than its box, turned 45 degrees across the bottom of a 50 by 20 mm
    // label, measures as on a label tall enough to hold it.
    let code = r#"{"type":"qr-code","id":"e","transform":{"x":24250,"y":18500,"width":1500,"height":3000,"rotationMillidegrees":45000},"zOrder":0,"data":"makersbrain:e3-21b-review-0123456789-abcdefghij-klmnopqrst-uvwxyz0123","errorCorrection":"M","quietZone":0}"#;
    let bottom = |height: i64| {
        let document = label(50_000, height, 254, &[code.into()], "");
        let bounds = render::measure_with_limits(&document, &ProcessingLimits::default())
            .unwrap()
            .content_bounds
            .unwrap();
        bounds.y + bounds.height
    };
    assert_eq!(bottom(20_000), 22_000);
    assert_eq!(bottom(60_000), 22_000);
}
