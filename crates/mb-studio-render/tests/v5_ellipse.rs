// SPDX-License-Identifier: AGPL-3.0-or-later
//! The outline of an ellipse: the dots inside the ellipse its box inscribes
//! and outside the one inset by the outline's width on every side, as a
//! rectangle's outline is inset and as mb-studio's canvas shows it
//! (`insetOutline`). The ring test it replaces kept the dots within about
//! 4t / (w h) of the edge, in parts of the radius, where a ring t dots wide
//! needs about 4t / w, so at 203 dpi a 15 by 9 mm ellipse printed 4 dots of
//! a 0.6 mm outline and none of a 0.2 mm one.
use std::collections::{BTreeSet, VecDeque};

use mb_studio_render::v5::Document;
use mb_studio_render::v5::render::{self, micrometres_to_dots};

/// Dots, as column and row.
type Dots = BTreeSet<(i64, i64)>;

/// Width, height and outline width, in micrometres: a 15 by 9 mm ellipse
/// with a 0.6 mm and a 0.2 mm outline and with the thinnest (one dot), a
/// circle, a large ellipse with a thick outline, a tall one, a small one,
/// and one whose outline leaves a hole a few dots wide.
const CASES: [(i64, i64, i64); 9] = [
    (15_000, 9_000, 600),
    (15_000, 9_000, 200),
    (15_000, 9_000, 100),
    (10_000, 10_000, 300),
    (40_000, 25_000, 1_000),
    (5_000, 20_000, 400),
    (3_000, 1_000, 200),
    (6_000, 4_000, 1_900),
    (6_000, 4_000, 1_000),
];

const DPIS: [u16; 2] = [203, 300];

/// One shape on a 60 mm square page, its box 5 mm from the top left corner,
/// with `extra` fields.
fn page(dpi: u16, shape: &str, case: (i64, i64, i64), extra: &str) -> Document {
    turned(dpi, shape, case, 0, extra)
}

/// [`page`] with the shape turned by `rotation` millidegrees.
fn turned(
    dpi: u16,
    shape: &str,
    (width, height, outline): (i64, i64, i64),
    rotation: i64,
    extra: &str,
) -> Document {
    let document = Document::from_json(&format!(
        r#"{{"version":5,"name":"ellipse","media":{{"width":60000,"height":60000,"unit":"micrometre","dpi":{dpi},"orientation":"portrait","printableBounds":{{"x":0,"y":0,"width":60000,"height":60000}},"shape":"rectangle"}},"coordinateSystem":{{"unit":"micrometre","origin":"top-left","rounding":"half-away-from-zero"}},"elements":[{{"type":"{shape}","id":"s","transform":{{"x":5000,"y":5000,"width":{width},"height":{height},"rotationMillidegrees":{rotation}}},"zOrder":0,"strokeWidth":{outline}{extra}}}],"resources":[],"fields":[],"extensions":{{}}}}"#
    ))
    .unwrap();
    document.validate().unwrap();
    document
}

/// The black dots of a page, thresholded as the renderer does by default.
fn print(document: &Document) -> Dots {
    let raster = render::render(document, Default::default()).unwrap();
    let mut dots = Dots::new();
    for y in 0..raster.height {
        for x in 0..raster.width {
            if raster.pixels[(y * raster.width + x) as usize] == 1 {
                dots.insert((i64::from(x), i64::from(y)));
            }
        }
    }
    dots
}

/// A shape's dots, from the top left corner of its box, and the box's size.
/// The box is where a filled rectangle with the same transform prints.
fn shape(dpi: u16, kind: &str, case: (i64, i64, i64), extra: &str) -> (Dots, i64, i64) {
    let filled = print(&page(dpi, "rectangle", case, r#","fill":true"#));
    let (left, top) = filled.first().copied().unwrap();
    let (right, bottom) = filled.last().copied().unwrap();
    let (w, h) = (right - left + 1, bottom - top + 1);
    assert_eq!(
        (w, h),
        (
            micrometres_to_dots(case.0, dpi),
            micrometres_to_dots(case.1, dpi)
        )
    );
    assert_eq!(filled.len() as i64, w * h);
    let dots = print(&page(dpi, kind, case, extra))
        .into_iter()
        .map(|(x, y)| (x - left, y - top))
        .collect();
    (dots, w, h)
}

fn outline(dpi: u16, case: (i64, i64, i64)) -> (Dots, i64, i64) {
    shape(dpi, "ellipse", case, r#","fill":false"#)
}

/// The outline's width in dots, as the renderer reads it: at least one.
fn outline_dots(case: (i64, i64, i64), dpi: u16) -> i64 {
    micrometres_to_dots(case.2, dpi).max(1)
}

/// The reference, in floating point: the dots whose centre is inside the w
/// by h ellipse and not strictly inside the (w - 2t) by (h - 2t) one, which
/// a ring that meets itself does not have.
fn inset_ring(w: i64, h: i64, t: i64) -> Dots {
    let (a, b) = (w as f64 / 2.0, h as f64 / 2.0);
    let (inner_a, inner_b) = (a - t as f64, b - t as f64);
    let mut dots = Dots::new();
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f64 + 0.5 - a, y as f64 + 0.5 - b);
            let outer = (px / a).powi(2) + (py / b).powi(2) <= 1.0;
            let inner = inner_a > 0.0
                && inner_b > 0.0
                && (px / inner_a).powi(2) + (py / inner_b).powi(2) < 1.0;
            if outer && !inner {
                dots.insert((x, y));
            }
        }
    }
    dots
}

/// Within 1% of the reference, or 2 dots for a small one.
fn assert_close(printed: &Dots, reference: &Dots, what: &str) {
    let tolerance = (reference.len() / 100).max(2);
    let differ = printed.symmetric_difference(reference).count();
    assert!(
        differ <= tolerance,
        "{what}: {} dots, the reference {}, {differ} differ",
        printed.len(),
        reference.len()
    );
}

#[test]
fn an_outline_prints_the_inset_ring() {
    for dpi in DPIS {
        for case in CASES {
            let (dots, w, h) = outline(dpi, case);
            let t = outline_dots(case, dpi);
            assert!(2 * t < w.min(h), "{case:?} at {dpi} dpi leaves a hole");
            assert_close(
                &dots,
                &inset_ring(w, h, t),
                &format!("{case:?} at {dpi} dpi"),
            );
            // An inset ring has pi / 4 of the inset rectangle's area, whatever
            // its width; the old test printed under 6% of it.
            let (rectangle, ..) = shape(dpi, "rectangle", case, r#","fill":false"#);
            let ratio = dots.len() as f64 / rectangle.len() as f64;
            assert!(
                (0.72..=0.85).contains(&ratio),
                "{case:?} at {dpi} dpi: {} dots, the rectangle {}",
                dots.len(),
                rectangle.len()
            );
        }
    }
}

#[test]
fn a_15_by_9_mm_ellipse_prints_its_outline_at_203_dpi() {
    // 120 by 72 dots: the old test printed 4, 0 and 0 dots of these.
    for (outline_um, expected) in [(600, 1_416), (200, 580), (100, 288), (1, 288)] {
        let (dots, ..) = outline(203, (15_000, 9_000, outline_um));
        assert_eq!(dots.len(), expected, "{outline_um} µm");
    }
}

#[test]
fn an_outline_that_meets_itself_fills_the_ellipse() {
    for dpi in DPIS {
        // 6 by 4 mm: at 203 dpi 48 by 32 dots, so a 2 mm outline (16 dots)
        // just meets itself; 1.9 mm (15 dots) leaves a hole 2 dots high.
        for outline_um in [2_000, 2_500, 4_000] {
            let case = (6_000, 4_000, outline_um);
            let (dots, w, h) = outline(dpi, case);
            assert!(2 * outline_dots(case, dpi) >= w.min(h));
            let (filled, ..) = shape(dpi, "ellipse", case, r#","fill":true"#);
            assert_eq!(dots, filled, "{case:?} at {dpi} dpi");
            assert_close(&dots, &inset_ring(w, h, w.max(h)), &format!("{case:?}"));
        }
        let (holed, ..) = outline(dpi, (6_000, 4_000, 1_900));
        let (filled, ..) = shape(dpi, "ellipse", (6_000, 4_000, 1_900), r#","fill":true"#);
        assert!(holed.is_subset(&filled) && holed.len() < filled.len());
    }
}

#[test]
fn no_outline_dot_falls_outside_the_box() {
    for dpi in DPIS {
        for case in CASES {
            let (dots, w, h) = outline(dpi, case);
            assert!(!dots.is_empty());
            for &(x, y) in &dots {
                assert!(
                    (0..w).contains(&x) && (0..h).contains(&y),
                    "{case:?} at {dpi} dpi: ({x}, {y}) outside {w} by {h}"
                );
            }
        }
    }
}

#[test]
fn the_ring_is_symmetric_on_both_axes() {
    for dpi in DPIS {
        for case in CASES {
            let (dots, w, h) = outline(dpi, case);
            let mirrored = |flip: &dyn Fn((i64, i64)) -> (i64, i64)| -> Dots {
                dots.iter().map(|&dot| flip(dot)).collect()
            };
            assert_eq!(mirrored(&|(x, y)| (w - 1 - x, y)), dots, "{case:?}");
            assert_eq!(mirrored(&|(x, y)| (x, h - 1 - y)), dots, "{case:?}");
        }
    }
}

#[test]
fn a_thin_outline_prints() {
    // 0.2 mm (2 dots at 203 and 300 dpi), 0.1 mm (1 dot) and the narrowest
    // outline, 1 µm, which prints one dot wide.
    for dpi in DPIS {
        for (width, height) in [
            (15_000, 9_000),
            (10_000, 10_000),
            (20_000, 10_000),
            (3_000, 1_000),
        ] {
            for outline_um in [200, 100, 1] {
                let case = (width, height, outline_um);
                let (dots, w, h) = outline(dpi, case);
                assert!(
                    dots.len() as i64 >= w + h,
                    "{case:?} at {dpi} dpi: {} dots",
                    dots.len()
                );
                // A one-dot outline on an ellipse flatter than 2 to 1 can
                // miss a dot at its shoulders, where the inset ellipse comes
                // within less than a dot of the edge.
                if width > 2 * height && outline_dots(case, dpi) == 1 {
                    continue;
                }
                // Paper reached from the centre, a dot at a time across an
                // edge, never meets the box's edge.
                let start = (w / 2, h / 2);
                assert!(!dots.contains(&start));
                let mut seen = Dots::from([start]);
                let mut queue = VecDeque::from([start]);
                while let Some((x, y)) = queue.pop_front() {
                    assert!(
                        x > 0 && y > 0 && x < w - 1 && y < h - 1,
                        "{case:?} at {dpi} dpi: the outline is open at ({x}, {y})"
                    );
                    for next in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                        if !dots.contains(&next) && seen.insert(next) {
                            queue.push_back(next);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_filled_ellipse_prints_its_whole_ellipse() {
    for dpi in DPIS {
        for case in CASES {
            let (dots, w, h) = shape(dpi, "ellipse", case, r#","fill":true"#);
            assert_close(
                &dots,
                &inset_ring(w, h, w.max(h)),
                &format!("{case:?} at {dpi} dpi"),
            );
        }
    }
}

#[test]
fn a_filled_ellipse_with_an_outline_colour_prints_the_inset_ring_over_its_fill() {
    // A light fill prints no dots at the default threshold; the outline
    // colour gives the shape its outline (v5), as a v6 shape with a fill and
    // a stroke projects.
    for dpi in DPIS {
        for case in CASES {
            let (dots, w, h) = shape(
                dpi,
                "ellipse",
                case,
                r##","fill":true,"fillColor":"#C0C0C0","strokeColor":"#000000""##,
            );
            assert_close(
                &dots,
                &inset_ring(w, h, outline_dots(case, dpi)),
                &format!("{case:?} at {dpi} dpi"),
            );
        }
    }
}

#[test]
fn a_rotated_outline_keeps_its_dots() {
    for dpi in DPIS {
        for case in &CASES[..6] {
            let (upright, ..) = outline(dpi, *case);
            let rotated = print(&turned(dpi, "ellipse", *case, 30_000, r#","fill":false"#));
            let differ = upright.len().abs_diff(rotated.len());
            assert!(
                differ <= (upright.len() * 3 / 100).max(4),
                "{case:?} at {dpi} dpi: {} dots upright, {} turned",
                upright.len(),
                rotated.len()
            );
        }
    }
}
