// SPDX-License-Identifier: AGPL-3.0-or-later
//! Barcodes and QR codes in the scene (story E4-08; see "Codes" in the
//! module documentation of [`scene`](super)): the group that draws one, laid
//! out on the scene's dots as v5 lays it out (`v5/render.rs`, `barcode` and
//! `qr`) and the editor's print path snaps a fitted QR code
//! (`engine/thermal-qr.ts`), or at its box size in a scene without a dpi.

use font8x8::{BASIC_FONTS, UnicodeFonts};
use qrcode::EcLevel;

use crate::codes::barcode::{self, Symbology as Encoding};
use crate::codes::qr::{self, Matrix, Snap};

use super::build::{coordinate, point};
use super::types::{
    BitmapCell, BitmapText, Code, Colour, ErrorCorrection, FillRule, Geometry, Group, Item, Paint,
    PathCommand, Rect, Shape, Symbology,
};

/// Micrometres in an inch: a dot at `dpi` is `INCH / dpi` micrometres.
const INCH: i128 = 25_400;

/// The rows of v5's human-readable line under a barcode's bars, in dots
/// (`v5/render.rs`, `barcode`): the bars stop this far above the box's
/// bottom, and the line's 8-dot glyphs stand on the box's bottom.
const LINE_BAND: i64 = 10;

/// Why a code could not be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    /// A length or a coordinate past [`MAX_COORDINATE`](super::MAX_COORDINATE).
    OutOfRange,
    /// The barcode's data has no bars in its type.
    Barcode,
    /// The QR code's data is empty or too long.
    Qr,
    /// The fitted QR code needs this many dots.
    QrTooSmall(u64),
}

/// An element's box on the page, in the document's whole micrometres: its
/// transform, from the origin of the zone it is drawn in.
#[derive(Debug, Clone, Copy)]
pub(super) struct Placed {
    pub x: i128,
    pub y: i128,
    pub width: u64,
    pub height: u64,
    /// The box as the scene holds it.
    pub bounds: Rect,
    /// Whether the element is turned.
    pub turned: bool,
}

/// What every item of a code's group shares: the colour and the element's
/// alpha.
#[derive(Debug, Clone)]
pub(super) struct Ink {
    pub colour: Colour,
    pub alpha: u16,
}

/// The group of a barcode.
pub(super) fn barcode(
    placed: &Placed,
    dpi: Option<u16>,
    symbology: Symbology,
    data: &str,
    human_readable: bool,
    ink: &Ink,
) -> Result<Group, Refusal> {
    let encoding = match symbology {
        Symbology::Code128 => Encoding::Code128,
        Symbology::Code39 => Encoding::Code39,
        Symbology::Ean13 => Encoding::Ean13,
        Symbology::UpcA => Encoding::UpcA,
    };
    let bars = barcode::modules(encoding, data).map_err(|_| Refusal::Barcode)?;
    let count = i64::try_from(bars.len()).map_err(|_| Refusal::OutOfRange)?;
    let dark = vec![
        bars.iter()
            .map(|&bar| if bar { '1' } else { '0' })
            .collect(),
    ];
    let mut items = Vec::new();
    match dpi {
        Some(dpi) => {
            // v5's `barcode`, on its placement of the box: whole-dot modules,
            // as many as fit, at least one, centred; the bars stop 10 dots
            // above the bottom for the line, and the line is v5's `text` at
            // 8 dots, centred, on the bottom, shrunk to fit.
            let dots = placement(placed, dpi);
            let module = (dots.width / count).max(1);
            let start = dots.x + (dots.width - module * count) / 2;
            let bar_height = if human_readable {
                (dots.height - LINE_BAND).max(1)
            } else {
                dots.height
            };
            let columns = (0..=count)
                .map(|index| on_dots(start + index * module, dpi))
                .collect::<Option<_>>()
                .ok_or(Refusal::OutOfRange)?;
            let rows = [dots.y, dots.y + bar_height]
                .into_iter()
                .map(|dot| on_dots(dot, dpi))
                .collect::<Option<_>>()
                .ok_or(Refusal::OutOfRange)?;
            items.push(modules(placed, columns, rows, dark, ink));
            if human_readable {
                let cells = line_cells(
                    data,
                    dots.x,
                    dots.y + bar_height,
                    dots.width,
                    dots.height - bar_height,
                );
                let dot = on_dots(1, dpi).ok_or(Refusal::OutOfRange)?;
                items.extend(line(dot, cells, ink));
            }
        }
        None => {
            // At its box size: the modules share the box's width, and the
            // line takes the band the editor's SVG export gives it (a
            // quarter of the height, at most 4 mm, `formats/svg-export.ts`),
            // drawn as v5 draws it in its 10 dots, a dot being a tenth of
            // the band, on that dot's grid from the page's corner.
            let (x, y) = (placed.bounds.x, placed.bounds.y);
            let (width, height) = (placed.bounds.width, placed.bounds.height);
            let band = if human_readable {
                (height / 4.0).min(4_000.0)
            } else {
                0.0
            };
            #[allow(clippy::cast_precision_loss)]
            let columns = (0..=count)
                .map(|index| coordinate(x + width * index as f64 / count as f64))
                .collect::<Option<_>>()
                .ok_or(Refusal::OutOfRange)?;
            let rows = [y, y + height - band]
                .into_iter()
                .map(coordinate)
                .collect::<Option<_>>()
                .ok_or(Refusal::OutOfRange)?;
            items.push(modules(placed, columns, rows, dark, ink));
            if human_readable {
                let dot = coordinate(band / 10.0)
                    .filter(|dot| *dot > 0.0)
                    .ok_or(Refusal::OutOfRange)?;
                let grid = |micrometres: f64| -> Option<i64> {
                    let dots = (micrometres / dot).round();
                    // Whole dots within an i64, as `BitmapCell` counts them.
                    #[allow(clippy::cast_possible_truncation)]
                    (dots.abs() < 9.0e15).then_some(dots as i64)
                };
                let edges = [x, x + width, y + height - band, y + height].map(grid);
                let [Some(left), Some(right), Some(top), Some(bottom)] = edges else {
                    return Err(Refusal::OutOfRange);
                };
                let cells = line_cells(data, left, top, right - left, bottom - top);
                items.extend(line(dot, cells, ink));
            }
        }
    }
    Ok(Group {
        code: Some(Code::Barcode {
            symbology,
            data: data.to_owned(),
            human_readable,
        }),
        items,
        ..code_group()
    })
}

/// The group of a QR code.
#[allow(clippy::too_many_arguments)]
pub(super) fn qr(
    placed: &Placed,
    dpi: Option<u16>,
    data: &str,
    error_correction: ErrorCorrection,
    quiet_zone: u8,
    fit_to_box: bool,
    ink: &Ink,
) -> Result<Group, Refusal> {
    let level = match error_correction {
        ErrorCorrection::L => EcLevel::L,
        ErrorCorrection::M => EcLevel::M,
        ErrorCorrection::Q => EcLevel::Q,
        ErrorCorrection::H => EcLevel::H,
    };
    let matrix = qr::encode(data, level).map_err(|_| Refusal::Qr)?;
    let size = i64::try_from(matrix.size).map_err(|_| Refusal::OutOfRange)?;
    let dark = matrix_rows(&matrix);
    let mut items = Vec::new();
    match (dpi, fit_to_box) {
        (Some(dpi), true) => {
            // The editor's print path (`thermalQrResource`, which the
            // projection draws, `project/qr.rs`): a square of whole dots on
            // the box's shorter side, its shared edges snapped to dots, which
            // v5 pastes centred in its placement of the box.
            let side = i128::from(placed.width.min(placed.height));
            let dots = u64::try_from((2 * side * i128::from(dpi) + INCH) / (2 * INCH))
                .map_err(|_| Refusal::OutOfRange)?;
            let snap = Snap::new(matrix.size, quiet_zone, dots).ok_or(Refusal::QrTooSmall(
                qr::dots_needed(matrix.size, quiet_zone),
            ))?;
            let box_dots = placement(placed, dpi);
            // The square v5 pastes the drawing into: as many dots as the
            // drawing has, since both round the shorter side to dots.
            let square = box_dots.width.min(box_dots.height);
            let left = box_dots.x + (box_dots.width - square) / 2;
            let top = box_dots.y + (box_dots.height - square) / 2;
            let edges = |corner: i64| -> Option<Vec<f64>> {
                (0..=matrix.size)
                    .map(|index| {
                        let edge = i64::try_from(snap.edge(index)).ok()?;
                        on_dots(corner + edge, dpi)
                    })
                    .collect()
            };
            let light = ink_is_light(&ink.colour);
            if !placed.turned {
                // v5 decodes the drawing on white (`v5/resources.rs`,
                // `decode_svg`) and pastes every dot of it, so the square
                // under the modules prints white over what is below.
                let corners = [left, top, left + square, top + square]
                    .map(|dot| on_dots(dot, dpi))
                    .into_iter()
                    .collect::<Option<Vec<f64>>>()
                    .ok_or(Refusal::OutOfRange)?;
                items.push(square_item(placed, &corners, ink.alpha)?);
            }
            // Turned, v5 merges the drawing darken-only, as it does a picture
            // (`rotate_layer`): neither its white square nor white modules
            // print.
            if !(placed.turned && light) {
                let columns = edges(left).ok_or(Refusal::OutOfRange)?;
                let rows = edges(top).ok_or(Refusal::OutOfRange)?;
                items.push(modules(placed, columns, rows, dark, ink));
            }
        }
        (Some(dpi), false) => {
            // v5's `qr`: whole-dot modules, as many as the box's shorter side
            // holds with the quiet zone, at least one, centred.
            let dots = placement(placed, dpi);
            let margin = i64::from(quiet_zone.min(16));
            let total = size + 2 * margin;
            let scale = (dots.width.min(dots.height) / total).max(1);
            let left = dots.x + (dots.width - total * scale) / 2 + margin * scale;
            let top = dots.y + (dots.height - total * scale) / 2 + margin * scale;
            let edges = |corner: i64| -> Option<Vec<f64>> {
                (0..=size)
                    .map(|index| on_dots(corner + index * scale, dpi))
                    .collect()
            };
            let columns = edges(left).ok_or(Refusal::OutOfRange)?;
            let rows = edges(top).ok_or(Refusal::OutOfRange)?;
            items.push(modules(placed, columns, rows, dark, ink));
        }
        (None, _) => {
            // At its box size, as the editor's SVG export draws it: square
            // modules filling the box's shorter side with the quiet zone,
            // centred.
            let (x, y) = (placed.bounds.x, placed.bounds.y);
            let (width, height) = (placed.bounds.width, placed.bounds.height);
            let side = width.min(height);
            let margin = f64::from(quiet_zone.min(16));
            #[allow(clippy::cast_precision_loss)]
            let total = size as f64 + 2.0 * margin;
            // From the corner of the square with the quiet zone.
            #[allow(clippy::cast_precision_loss)]
            let edges = |corner: f64| -> Option<Vec<f64>> {
                (0..=size)
                    .map(|index| coordinate(corner + side * (margin + index as f64) / total))
                    .collect()
            };
            let columns = edges(x + (width - side) / 2.0).ok_or(Refusal::OutOfRange)?;
            let rows = edges(y + (height - side) / 2.0).ok_or(Refusal::OutOfRange)?;
            items.push(modules(placed, columns, rows, dark, ink));
        }
    }
    Ok(Group {
        code: Some(Code::Qr {
            data: data.to_owned(),
            error_correction,
            quiet_zone,
            fit_to_box,
        }),
        items,
        ..code_group()
    })
}

/// A code's group, before its code and items.
fn code_group() -> Group {
    Group {
        element: None,
        locked: false,
        transform: None,
        clip: None,
        code: None,
        opacity: None,
        items: Vec::new(),
    }
}

/// The shape of a code's modules, in its colour.
fn modules(
    placed: &Placed,
    columns: Vec<f64>,
    rows: Vec<f64>,
    dark: Vec<String>,
    ink: &Ink,
) -> Item {
    Item::Shape(Shape {
        bounds: placed.bounds,
        geometry: Geometry::Modules {
            columns,
            rows,
            dark,
        },
        fill: Some(Paint::Solid {
            colour: ink.colour.clone(),
        }),
        stroke: None,
        alpha: ink.alpha,
    })
}

/// The white square under a fitted QR code's modules: `corners` its left,
/// top, right and bottom edges, on whole dots.
fn square_item(placed: &Placed, corners: &[f64], alpha: u16) -> Result<Item, Refusal> {
    let [left, top, right, bottom] = corners else {
        return Err(Refusal::OutOfRange);
    };
    let at = |x: f64, y: f64| point(x, y).ok_or(Refusal::OutOfRange);
    Ok(Item::Shape(Shape {
        bounds: placed.bounds,
        geometry: Geometry::Path {
            commands: vec![
                PathCommand::MoveTo(at(*left, *top)?),
                PathCommand::LineTo(at(*right, *top)?),
                PathCommand::LineTo(at(*right, *bottom)?),
                PathCommand::LineTo(at(*left, *bottom)?),
                PathCommand::Close,
            ],
            fill_rule: FillRule::Nonzero,
        },
        fill: Some(Paint::Solid {
            colour: Colour {
                rgba: [255, 255, 255, 255],
                spot: None,
            },
        }),
        stroke: None,
        alpha,
    }))
}

/// A barcode's human-readable line, unless no dot of it is lit.
fn line(dot: f64, cells: Vec<BitmapCell>, ink: &Ink) -> Option<Item> {
    (!cells.is_empty()).then(|| {
        Item::BitmapText(BitmapText {
            dot,
            scale: 1,
            colour: ink.colour.clone(),
            slant: 0,
            cells,
            rules: Vec::new(),
            clip: None,
            alpha: ink.alpha,
        })
    })
}

/// The matrix's rows as [`Geometry::Modules`] writes them.
fn matrix_rows(matrix: &Matrix) -> Vec<String> {
    matrix
        .modules
        .chunks(matrix.size.max(1))
        .map(|row| {
            row.iter()
                .map(|&dark| if dark { '1' } else { '0' })
                .collect()
        })
        .collect()
}

/// Whether v5 prints the colour white rather than black in a code
/// (`Ink::machine_readable`): its Rec. 709 luma, rounded down, is 128 or
/// more.
fn ink_is_light(colour: &Colour) -> bool {
    let [r, g, b, _] = colour.rgba.map(u32::from);
    (2126 * r + 7152 * g + 722 * b) / 10_000 >= 128
}

/// v5's placement of an element's box, in dots (`v5/render.rs`,
/// `placement_px`): its width and height rounded to dots, at least one, and
/// its centre rounded to dots, halves away from zero, the box starting half
/// its width, rounded down, before that centre.
#[derive(Debug, Clone, Copy)]
pub(super) struct Dots {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

pub(super) fn placement(placed: &Placed, dpi: u16) -> Dots {
    let dpi = i128::from(dpi);
    let length = |micrometres: u64| round_ratio(i128::from(micrometres) * dpi, INCH).max(1);
    let (width, height) = (length(placed.width), length(placed.height));
    let centre =
        |start: i128, length: u64| round_ratio((2 * start + i128::from(length)) * dpi, 2 * INCH);
    let x = centre(placed.x, placed.width) - width / 2;
    let y = centre(placed.y, placed.height) - height / 2;
    // A valid document's boxes are within 10^8 µm, under 2^29 dots at the
    // highest dpi; past an i64 the coordinates are refused anyway.
    let clamp = |value: i128| i64::try_from(value).unwrap_or(i64::MAX / 4);
    Dots {
        x: clamp(x),
        y: clamp(y),
        width: clamp(width),
        height: clamp(height),
    }
}

/// v5's `round_ratio`: `n / d` rounded to the nearest whole number, halves
/// away from zero, for `d` above 0.
fn round_ratio(n: i128, d: i128) -> i128 {
    let rounded = (n.abs() + d / 2) / d;
    if n < 0 { -rounded } else { rounded }
}

/// The micrometres of the dot edge `dot` dots from the page's corner, at
/// `dpi`, as the scene holds them: whole nanometres, so that each edge lies
/// within a millionth of a dot of its dot.
pub(super) fn on_dots(dot: i64, dpi: u16) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)]
    coordinate(dot as f64 * 25_400.0 / f64::from(dpi))
}

/// The cells of a barcode's human-readable line, v5's `text` for the line
/// (`v5/render.rs`, `barcode`): the data's characters in the bitmap face at
/// its own size, 8 dots, one line of as many whole 8-dot cells as the box's
/// width holds, at least one, centred and standing on the box's bottom,
/// clipped to the box, `x`, `y`, `width` and `height` in dots. A character
/// without a glyph takes its cell and draws nothing. A cell keeps only the
/// dots of its glyph inside the box, and a cell with none is left out.
fn line_cells(data: &str, x: i64, y: i64, width: i64, height: i64) -> Vec<BitmapCell> {
    const CELL: i64 = 8;
    let most = usize::try_from((width / CELL).max(1)).unwrap_or(usize::MAX);
    let characters: Vec<char> = data.chars().take(most).collect();
    let count = i64::try_from(characters.len()).unwrap_or(i64::MAX);
    let first = x + (width - count.saturating_mul(CELL)) / 2;
    // One line, whose 8-dot glyph stands on the box's bottom, however low the
    // box: v5 keeps at least one line (`lines_with_baseline_inside`).
    let top = y + height - CELL;
    let mut cells = Vec::new();
    for (at, character) in (0_i64..).zip(characters) {
        let Some(glyph) = BASIC_FONTS.get(character) else {
            continue;
        };
        let left = first + at * CELL;
        let mut rows = [0u8; 8];
        for (row, (bits, kept)) in (0_i64..).zip(glyph.iter().zip(&mut rows)) {
            let dot_y = top + row;
            if dot_y < y || dot_y >= y + height {
                continue;
            }
            for column in 0..8 {
                let dot_x = left + i64::from(column);
                if bits & (1 << column) != 0 && dot_x >= x && dot_x < x + width {
                    *kept |= 1 << column;
                }
            }
        }
        if rows.iter().any(|row| *row != 0) {
            cells.push(BitmapCell {
                x: left,
                y: top,
                rows,
            });
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::{line_cells, round_ratio};

    #[test]
    fn ratios_round_halves_away_from_zero() {
        assert_eq!(round_ratio(5, 2), 3);
        assert_eq!(round_ratio(-5, 2), -3);
        assert_eq!(round_ratio(4, 3), 1);
        assert_eq!(round_ratio(-4, 3), -1);
    }

    /// A line in a box too narrow for one cell keeps its first character,
    /// centred, clipped to the box; a box lower than a glyph keeps the
    /// glyph's bottom rows.
    #[test]
    fn the_line_is_clipped_to_its_box() {
        // `I` in font8x8: rows 0x1E, 0x0C, ... 0x1E, 0x00.
        let cells = line_cells("II", 100, 50, 4, 10);
        assert_eq!(cells.len(), 1);
        // Centred: 100 + (4 - 8) / 2, truncated towards zero, is 98.
        assert_eq!((cells[0].x, cells[0].y), (98, 52));
        // Columns 2 to 5 of the cell are dots 100 to 103.
        assert!(cells[0].rows.iter().all(|row| row & !0b0011_1100 == 0));
        let low = line_cells("I", 0, 0, 16, 3);
        assert_eq!(low[0].y, -5);
        assert_eq!(&low[0].rows[..5], &[0; 5]);
        assert!(line_cells(" ", 0, 0, 16, 10).is_empty());
    }
}
