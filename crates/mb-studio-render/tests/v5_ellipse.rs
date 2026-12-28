// SPDX-License-Identifier: AGPL-3.0-or-later
//! The outline of an ellipse: the band t dots wide about the ellipse that
//! runs half the outline's width inside the box, the dots whose centre is
//! within t / 2 of it, as an SVG stroke of that ellipse covers them and as
//! mb-studio's canvas shows it (`insetOutline`). The ring test it replaces
//! kept the dots within about 4t / (w h) of the edge, in parts of the
//! radius, where a ring t dots wide needs about 4t / w, so at 203 dpi a 15
//! by 9 mm ellipse printed 4 dots of a 0.6 mm outline and none of a 0.2 mm
//! one.
use std::collections::{BTreeSet, VecDeque};
use std::f64::consts::PI;

use mb_studio_render::v5::Document;
use mb_studio_render::v5::render::{self, micrometres_to_dots};

/// Dots, as column and row.
type Dots = BTreeSet<(i64, i64)>;

/// Width, height and outline width, in micrometres: a 15 by 9 mm ellipse
/// with a 0.6 mm and a 0.2 mm outline and with the thinnest (one dot), a
/// circle, a large ellipse with a thick outline, a tall one, a small flat
/// one, two flat ones of 6 to 1, one whose outline leaves a hole a few dots
/// wide, and a small one with a thick outline.
const CASES: [(i64, i64, i64); 11] = [
    (15_000, 9_000, 600),
    (15_000, 9_000, 200),
    (15_000, 9_000, 100),
    (10_000, 10_000, 300),
    (40_000, 25_000, 1_000),
    (5_000, 20_000, 400),
    (3_000, 1_000, 200),
    (6_000, 1_000, 100),
    (7_500, 1_250, 200),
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

/// The dots whose centre is inside the w by h ellipse, in floating point.
fn whole_ellipse(w: i64, h: i64) -> Dots {
    let (a, b) = (w as f64 / 2.0, h as f64 / 2.0);
    let mut dots = Dots::new();
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f64 + 0.5 - a, y as f64 + 0.5 - b);
            if (px / a) * (px / a) + (py / b) * (py / b) <= 1.0 {
                dots.insert((x, y));
            }
        }
    }
    dots
}

/// The reference band, by another method than the renderer's: discs t
/// across stamped at points of the (w - t) by (h - t) ellipse at most 0.02
/// dots apart, each marking the dots whose centre it holds, and the dots
/// near the band's edges measured again from the nearest point, found by a
/// golden-section search between the stamped points either side. A dot
/// exactly t / 2 away, which rounding could put either side, is in it, as
/// the renderer, deciding those on the major axis in integers, has it. For
/// an outline that meets itself (2t >= min(w, h)) the discs cover the
/// inside of the centre line too, as the stroke does. An outline as wide as
/// the box's shorter side or wider has no centre line: the renderer fills
/// the ellipse.
fn band(w: i64, h: i64, t: i64) -> Dots {
    if t >= w.min(h) {
        return whole_ellipse(w, h);
    }
    let (a, b, r) = ((w - t) as f64 / 2.0, (h - t) as f64 / 2.0, t as f64 / 2.0);
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let steps = (2.0 * PI * a.max(b) / 0.02).ceil() as usize;
    let apart = |x: i64, y: i64, angle: f64| {
        let (dx, dy) = (
            x as f64 + 0.5 - cx - a * angle.cos(),
            y as f64 + 0.5 - cy - b * angle.sin(),
        );
        dx * dx + dy * dy
    };
    // Each dot's squared distance from the nearest stamped point, and its
    // angle.
    let mut nearest = vec![(f64::INFINITY, 0.0); (w * h) as usize];
    for step in 0..steps {
        let angle = 2.0 * PI * step as f64 / steps as f64;
        let (qx, qy) = (cx + a * angle.cos(), cy + b * angle.sin());
        let columns = ((qx - r - 1.0).floor() as i64).max(0)..((qx + r + 1.0).ceil() as i64).min(w);
        for x in columns {
            let rows =
                ((qy - r - 1.0).floor() as i64).max(0)..((qy + r + 1.0).ceil() as i64).min(h);
            for y in rows {
                let cell = &mut nearest[(y * w + x) as usize];
                let distance = apart(x, y, angle);
                if distance < cell.0 {
                    *cell = (distance, angle);
                }
            }
        }
    }
    let spacing = 2.0 * PI / steps as f64;
    let golden = (5f64.sqrt() - 1.0) / 2.0;
    let mut dots = Dots::new();
    for y in 0..h {
        for x in 0..w {
            let (mut distance, angle) = nearest[(y * w + x) as usize];
            if (distance.sqrt() - r).abs() < 0.01 {
                let (mut low, mut high) = (angle - spacing, angle + spacing);
                for _ in 0..80 {
                    let (one, two) = (high - (high - low) * golden, low + (high - low) * golden);
                    if apart(x, y, one) < apart(x, y, two) {
                        high = two;
                    } else {
                        low = one;
                    }
                }
                distance = distance.min(apart(x, y, (low + high) / 2.0));
            }
            if distance <= r * r + 1e-9 {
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
fn an_outline_prints_its_band() {
    for dpi in DPIS {
        for case in CASES {
            let (dots, w, h) = outline(dpi, case);
            let t = outline_dots(case, dpi);
            assert!(2 * t < w.min(h), "{case:?} at {dpi} dpi leaves a hole");
            assert_eq!(dots, band(w, h, t), "{case:?} at {dpi} dpi");
            // A band t wide covers about the centre line's length times t,
            // the length by Ramanujan's approximation, within 8% for the
            // one-dot ones; the old test printed 5% of it at most.
            let (a, b) = ((w - t) as f64 / 2.0, (h - t) as f64 / 2.0);
            let length = PI * (3.0 * (a + b) - ((3.0 * a + b) * (a + 3.0 * b)).sqrt());
            let area = length * t as f64;
            assert!(
                (dots.len() as f64 - area).abs() <= (area * 0.08).max(4.0),
                "{case:?} at {dpi} dpi: {} dots, the band's area {area:.0}",
                dots.len()
            );
        }
    }
}

#[test]
fn a_15_by_9_mm_ellipse_prints_its_outline_at_203_dpi() {
    // 120 by 72 dots: the old test printed 4, 0 and 0 dots of these.
    for (outline_um, expected) in [(600, 1_464), (200, 592), (100, 288), (1, 288)] {
        let (dots, ..) = outline(203, (15_000, 9_000, outline_um));
        assert_eq!(dots.len(), expected, "{outline_um} µm");
    }
}

#[test]
fn a_dot_exactly_half_the_outline_away_prints() {
    // On the major axis, short of the centre of curvature of its end, the
    // nearest points are off the axis: at 203 dpi a 165 by 11 dot ellipse
    // with a 4 dot outline has the centre line 80.5 by 3.5 dots, and the
    // dots 66 dots from the centre on the major axis are exactly 2 from it.
    let micrometres = |dots: i64| (dots * 25_400 + 101) / 203;
    for (w, h, t, on_axis) in [(165, 11, 4, [16, 148]), (277, 7, 2, [12, 264])] {
        for turned in [false, true] {
            let (across, down) = if turned { (h, w) } else { (w, h) };
            let case = (micrometres(across), micrometres(down), micrometres(t));
            let (dots, ..) = outline(203, case);
            for along in on_axis {
                let dot = if turned {
                    (h / 2, along)
                } else {
                    (along, h / 2)
                };
                assert!(dots.contains(&dot), "{across} by {down} dots: {dot:?}");
            }
            assert_eq!(dots, band(across, down, t), "{across} by {down} dots");
        }
    }
}

#[test]
fn an_outline_that_meets_itself_prints_its_stroke() {
    for dpi in DPIS {
        // 6 by 4 mm: at 203 dpi 48 by 32 dots, so a 2 mm outline (16 dots)
        // just meets itself, and 2.5 mm (20 dots) more so: the stroke covers
        // the whole ellipse and reaches a little past it at the shoulders.
        // 1.9 mm (15 dots) leaves a hole.
        for outline_um in [2_000, 2_500] {
            let case = (6_000, 4_000, outline_um);
            let (dots, w, h) = outline(dpi, case);
            let t = outline_dots(case, dpi);
            assert!(2 * t >= w.min(h) && t < w.min(h), "{case:?} at {dpi} dpi");
            assert_eq!(dots, band(w, h, t), "{case:?} at {dpi} dpi");
            let (filled, ..) = shape(dpi, "ellipse", case, r#","fill":true"#);
            assert!(filled.is_subset(&dots), "{case:?} at {dpi} dpi");
            assert!(dots.len() > filled.len(), "{case:?} at {dpi} dpi");
        }
        // 4 mm is as wide as the box's shorter side or wider: there is no
        // centre line, and the outline fills the ellipse.
        let case = (6_000, 4_000, 4_000);
        let (dots, w, h) = outline(dpi, case);
        assert!(outline_dots(case, dpi) >= w.min(h));
        let (filled, ..) = shape(dpi, "ellipse", case, r#","fill":true"#);
        assert_eq!(dots, filled, "{case:?} at {dpi} dpi");
        assert_close(&dots, &whole_ellipse(w, h), &format!("{case:?}"));
        let (holed, w, h) = outline(dpi, (6_000, 4_000, 1_900));
        assert!(!holed.contains(&(w / 2, h / 2)), "at {dpi} dpi");
    }
}

#[test]
fn a_thicker_outline_never_prints_fewer_dots() {
    // Where the outline first meets itself: a 40 by 4 mm ellipse with a
    // 2 mm outline against 1.9 mm, and a 15 by 2 mm one with a 1 mm outline
    // against 0.9 mm, at 300 dpi; and 6 by 4 mm with a 2 mm outline at 203
    // dpi. Painting only the box's ellipse there printed 17,452, 3,348 and
    // 1,208 dots, fewer than the thinner outline.
    for (case, thinner, expected) in [
        ((40_000, 4_000, 2_000), 1_900, 19_372),
        ((15_000, 2_000, 1_000), 900, 3_676),
    ] {
        let (dots, w, h) = outline(300, case);
        let t = outline_dots(case, 300);
        assert!(2 * t >= w.min(h), "{case:?}");
        assert_eq!(dots.len(), expected, "{case:?}");
        assert_eq!(dots, band(w, h, t), "{case:?}");
        let (holed, ..) = outline(300, (case.0, case.1, thinner));
        assert!(
            holed.len() < dots.len(),
            "{case:?}: {} dots at {thinner} µm",
            holed.len()
        );
    }
    let (dots, ..) = outline(203, (6_000, 4_000, 2_000));
    assert_eq!(dots.len(), 1_224);
    // At 203 dpi, every width of outline from one dot to one short of the
    // box's shorter side prints at least as many dots as the one a dot
    // thinner.
    let micrometres = |dots: i64| (dots * 25_400 + 101) / 203;
    for (w, h) in [
        (48, 32),
        (320, 32),
        (120, 16),
        (40, 40),
        (24, 8),
        (60, 10),
        (33, 120),
    ] {
        let mut fewest = 0;
        for t in 1..w.min(h) {
            let (dots, ..) = outline(203, (micrometres(w), micrometres(h), micrometres(t)));
            assert!(
                dots.len() >= fewest,
                "{w} by {h} dots: t = {t} prints {}, t = {} printed {fewest}",
                dots.len(),
                t - 1
            );
            fewest = dots.len();
        }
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

/// Paper reached from the box's centre, a dot at a time across an edge,
/// never meets the box's edge: the outline is a closed ring.
fn assert_closed(dots: &Dots, w: i64, h: i64, what: &str) {
    let start = (w / 2, h / 2);
    assert!(!dots.contains(&start), "{what}");
    let mut seen = Dots::from([start]);
    let mut queue = VecDeque::from([start]);
    while let Some((x, y)) = queue.pop_front() {
        assert!(
            x > 0 && y > 0 && x < w - 1 && y < h - 1,
            "{what}: the outline is open at ({x}, {y})"
        );
        for next in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
            if !dots.contains(&next) && seen.insert(next) {
                queue.push_back(next);
            }
        }
    }
}

#[test]
fn a_thin_outline_is_a_closed_ring() {
    // 0.2 mm (2 dots at 203 and 300 dpi), 0.1 mm (1 dot) and the narrowest
    // outline, 1 µm, which prints one dot wide, on a 15 by 9 mm ellipse, a
    // circle, a 2 to 1 one, and flat ones of 3 and 6 to 1: at 203 dpi 24 by
    // 8, 48 by 8 and 60 by 10 dots. The ring inside the ellipse and outside
    // the one inset by t is open at the shoulders of a one-dot outline on an
    // ellipse flatter than about 2.1 to 1, 24 by 8 dots among them.
    let boxes = [
        (15_000, 9_000),
        (10_000, 10_000),
        (20_000, 10_000),
        (3_000, 1_000),
        (6_000, 1_000),
        (7_500, 1_250),
    ];
    for dpi in DPIS {
        for (width, height) in boxes {
            for outline_um in [200, 100, 1] {
                let case = (width, height, outline_um);
                let (dots, w, h) = outline(dpi, case);
                assert!(
                    dots.len() as i64 >= w + h,
                    "{case:?} at {dpi} dpi: {} dots",
                    dots.len()
                );
                assert_closed(&dots, w, h, &format!("{case:?} at {dpi} dpi"));
            }
        }
    }
}

#[test]
fn a_one_or_two_dot_outline_is_closed_up_to_8_to_1() {
    // At 203 dpi, ellipses 8 to 24 dots high and up to 8 times as wide.
    let micrometres = |dots: i64| (dots * 25_400 + 101) / 203;
    for h in [8, 10, 12, 16, 24] {
        for w in (h..=8 * h).step_by(3) {
            for t in [1, 2] {
                let case = (micrometres(w), micrometres(h), micrometres(t));
                let (dots, ..) = outline(203, case);
                assert_eq!(outline_dots(case, 203), t);
                assert_closed(&dots, w, h, &format!("{w} by {h} dots, t = {t}"));
            }
        }
    }
}

/// The band's width across its centre line, the (w - t) by (h - t) ellipse,
/// at the points of it at `degrees` of its parameter: the printed dots whose
/// nearest point of the centre line lies within `SPAN / 2` dots of arc of
/// that point, per dot of arc, so the width measured along the normals there.
/// Nearest points are found as [`band`] finds them, from points of the
/// centre line 0.05 dots apart.
fn widths_across(dots: &Dots, w: i64, h: i64, t: i64, degrees: &[i64]) -> Vec<f64> {
    const SPAN: f64 = 8.0;
    let (a, b, r) = (
        (w - t) as f64 / 2.0,
        (h - t) as f64 / 2.0,
        t as f64 / 2.0 + 1.5,
    );
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let point = |angle: f64| (cx + a * angle.cos(), cy + b * angle.sin());
    let steps = (2.0 * PI * a.max(b) / 0.05).ceil() as usize;
    // Each step's arc length from the parameter's 0, and the whole length.
    let mut arc = Vec::with_capacity(steps + 1);
    let mut length = 0.0;
    let mut last = point(0.0);
    for step in 0..=steps {
        let next = point(2.0 * PI * step as f64 / steps as f64);
        length += ((next.0 - last.0).powi(2) + (next.1 - last.1).powi(2)).sqrt();
        arc.push(length);
        last = next;
    }
    let mut nearest = vec![(f64::INFINITY, 0.0); (w * h) as usize];
    for (step, &along) in arc.iter().enumerate().take(steps) {
        let (qx, qy) = point(2.0 * PI * step as f64 / steps as f64);
        let columns = ((qx - r).floor() as i64).max(0)..((qx + r).ceil() as i64).min(w);
        for x in columns {
            let rows = ((qy - r).floor() as i64).max(0)..((qy + r).ceil() as i64).min(h);
            for y in rows {
                let (dx, dy) = (x as f64 + 0.5 - qx, y as f64 + 0.5 - qy);
                let cell = &mut nearest[(y * w + x) as usize];
                if dx * dx + dy * dy < cell.0 {
                    *cell = (dx * dx + dy * dy, along);
                }
            }
        }
    }
    degrees
        .iter()
        .map(|&degree| {
            let at = arc[(steps as i64 * degree / 360) as usize];
            let near = dots
                .iter()
                .filter(|&&(x, y)| {
                    let apart = (nearest[(y * w + x) as usize].1 - at).abs();
                    apart.min(length - apart) <= SPAN / 2.0
                })
                .count();
            near as f64 / SPAN
        })
        .collect()
}

#[test]
fn the_band_is_as_wide_as_the_outline_along_its_normals() {
    // The cases above and thick outlines on flat ellipses, where the ring
    // between the ellipse and the one inset by t is a dot or more thinner
    // than t at the shoulders: 40 by 160 dots and a 0.5 to 2 mm outline at
    // 203 dpi is 5.75 dots wide there.
    let thick = [
        (5_000, 20_000, 1_000),
        (20_000, 5_000, 1_000),
        (40_000, 10_000, 1_500),
    ];
    let degrees: Vec<i64> = (0..=90).step_by(5).collect();
    for dpi in DPIS {
        for case in CASES.iter().chain(&thick) {
            let (dots, w, h) = outline(dpi, *case);
            let t = outline_dots(*case, dpi);
            let (a, b) = ((w - t) as f64 / 2.0, (h - t) as f64 / 2.0);
            for (degree, width) in degrees.iter().zip(widths_across(&dots, w, h, t, &degrees)) {
                // Where the centre line turns tighter than half the outline,
                // at the ends of a flat ellipse with a thick outline, the
                // band spreads round the outside of the turn and fills in
                // its inside, as a stroke does, so it has more dots there.
                let angle = (*degree as f64).to_radians();
                let curve =
                    ((a * angle.sin()).powi(2) + (b * angle.cos()).powi(2)).powf(1.5) / (a * b);
                let widest = if curve >= t as f64 / 2.0 {
                    t as f64 + 1.0
                } else {
                    f64::INFINITY
                };
                assert!(
                    width >= t as f64 - 1.0 && width <= widest,
                    "{case:?} at {dpi} dpi, {degree} degrees: {width:.2} dots wide, the outline {t}"
                );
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
                &whole_ellipse(w, h),
                &format!("{case:?} at {dpi} dpi"),
            );
        }
    }
}

#[test]
fn a_filled_ellipse_with_an_outline_colour_prints_the_band_over_its_fill() {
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
            let t = outline_dots(case, dpi);
            assert_eq!(dots, band(w, h, t), "{case:?} at {dpi} dpi");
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
