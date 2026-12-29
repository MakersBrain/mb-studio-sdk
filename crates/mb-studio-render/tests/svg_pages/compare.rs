// SPDX-License-Identifier: AGPL-3.0-or-later
//! How far resvg's render of an SVG page is from poppler's render of the
//! PDF backend's page of the same scene: the comparison of
//! `tests/pdf_pages.rs` (story E4-23), with its tolerances, which held the
//! PDF backend to its reference render.

use resvg::tiny_skia::Pixmap;

use crate::pdf_support::Rgb;

/// A pixel of resvg's render, which is opaque.
fn svg_at(svg: &Pixmap, x: u32, y: u32) -> [u8; 3] {
    let pixel = svg.pixel(x, y).unwrap().demultiply();
    [pixel.red(), pixel.green(), pixel.blue()]
}

/// How far apart two colours are: their largest difference in a channel.
pub fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3)
        .map(|channel| a[channel].abs_diff(b[channel]))
        .max()
        .unwrap()
}

/// Where poppler's render of a page differs from resvg's render of its SVG,
/// at the same size.
///
/// Two renderers do not agree pixel for pixel where an edge crosses a
/// pixel: poppler samples a pixel's coverage on a 4 by 4 grid where
/// tiny-skia computes it, smooths an image it enlarges less than 4 times
/// whatever its `/Interpolate`, rounds an image's edges and a tiling
/// pattern's cells to whole pixels, and a bar of a barcode is a fraction of
/// a pixel wide at 4 pixels a millimetre. So the renders are compared in
/// two ways, each with its own tolerance:
///
/// - where both are flat, every channel of the 5 by 5 pixels about a pixel
///   within 4 levels in each, the insides of shapes, they agree within
///   [`FLAT_TOLERANCE`]: each colour, alpha and composite;
/// - everywhere, both averaged over 5 by 5 pixels, 1.25 mm, and each pixel
///   held to the nearest of the other's 3 by 3 pixels about it, both ways:
///   within [`BLURRED_TOLERANCE`], and over 16 on at most
///   [`BLURRED_SHARE`] of the page.
#[derive(Debug)]
pub struct Comparison {
    /// The largest difference where both renders are flat, and where.
    flat: (u8, (u32, u32)),
    /// The largest difference of the averaged renders, and where.
    blurred: (f64, (u32, u32)),
    /// The share of the page where the averaged renders differ by more
    /// than 16.
    blurred_share: f64,
}

/// See [`Comparison`].
const FLAT_TOLERANCE: u8 = 4;
/// See [`Comparison`].
const BLURRED_TOLERANCE: f64 = 64.0;
/// See [`Comparison`].
const BLURRED_SHARE: f64 = 0.05;

impl Comparison {
    pub fn of(poppler: &Rgb, svg: &Pixmap) -> Comparison {
        let (width, height) = (svg.width(), svg.height());
        assert_eq!((poppler.width, poppler.height), (width, height));
        let renders: [Vec<[u8; 3]>; 2] = [
            (0..height)
                .flat_map(|y| (0..width).map(move |x| poppler.at(x, y)))
                .collect(),
            (0..height)
                .flat_map(|y| (0..width).map(move |x| svg_at(svg, x, y)))
                .collect(),
        ];
        let at = |x: u32, y: u32| (y * width + x) as usize;
        let around = |x: u32, y: u32, reach: u32| {
            (y.saturating_sub(reach)..=(y + reach).min(height - 1)).flat_map(move |ny| {
                (x.saturating_sub(reach)..=(x + reach).min(width - 1)).map(move |nx| (nx, ny))
            })
        };
        let flat = |render: &[[u8; 3]], x: u32, y: u32| {
            let mut low = [u8::MAX; 3];
            let mut high = [0; 3];
            for (nx, ny) in around(x, y, 2) {
                for channel in 0..3 {
                    low[channel] = low[channel].min(render[at(nx, ny)][channel]);
                    high[channel] = high[channel].max(render[at(nx, ny)][channel]);
                }
            }
            (0..3).all(|channel| high[channel] - low[channel] <= 4)
        };
        let blurred: Vec<Vec<[f64; 3]>> = renders
            .iter()
            .map(|render| {
                (0..height)
                    .flat_map(|y| (0..width).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let mut sum = [0.0; 3];
                        let mut count = 0.0;
                        for (nx, ny) in around(x, y, 2) {
                            for channel in 0..3 {
                                sum[channel] += f64::from(render[at(nx, ny)][channel]);
                            }
                            count += 1.0;
                        }
                        sum.map(|total| total / count)
                    })
                    .collect()
            })
            .collect();
        let nearest = |from: &[[f64; 3]], to: &[[f64; 3]], x: u32, y: u32| {
            around(x, y, 1)
                .map(|(nx, ny)| {
                    (0..3)
                        .map(|channel| (from[at(x, y)][channel] - to[at(nx, ny)][channel]).abs())
                        .fold(0.0, f64::max)
                })
                .fold(f64::MAX, f64::min)
        };
        let mut comparison = Comparison {
            flat: (0, (0, 0)),
            blurred: (0.0, (0, 0)),
            blurred_share: 0.0,
        };
        let mut over = 0;
        for y in 0..height {
            for x in 0..width {
                if flat(&renders[0], x, y) && flat(&renders[1], x, y) {
                    let difference = distance(renders[0][at(x, y)], renders[1][at(x, y)]);
                    if difference > comparison.flat.0 {
                        comparison.flat = (difference, (x, y));
                    }
                }
                let difference = nearest(&blurred[0], &blurred[1], x, y).max(nearest(
                    &blurred[1],
                    &blurred[0],
                    x,
                    y,
                ));
                if difference > comparison.blurred.0 {
                    comparison.blurred = (difference, (x, y));
                }
                if difference > 16.0 {
                    over += 1;
                }
            }
        }
        comparison.blurred_share = f64::from(over) / f64::from(width * height);
        comparison
    }

    pub fn within_tolerance(&self) -> bool {
        self.flat.0 <= FLAT_TOLERANCE
            && self.blurred.0 <= BLURRED_TOLERANCE
            && self.blurred_share <= BLURRED_SHARE
    }
}
