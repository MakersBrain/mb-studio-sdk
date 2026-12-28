// SPDX-License-Identifier: AGPL-3.0-or-later
//! The fitted QR code the editor prints (`engine/thermal-qr.ts:15-40`): the
//! QR code of the npm `qrcode` package, which the editor's `encodeQr` calls
//! (`core/codes/encoders.ts:8-16`), drawn as an SVG whose modules are
//! snapped to printer dots.
//!
//! The QR code is `codes::qr`'s port of the npm package (story E3-02, moved
//! there in story E4-08 so that the scene draws the same modules), and its
//! modules are snapped to dots by `codes::qr::Snap`, as the scene snaps a
//! fitted code's.

use qrcode::EcLevel;

use crate::codes::qr::{Matrix, Snap, dots_needed, encode};
use crate::model::generated::{ColorRef, ElementErrorCorrection};
use crate::v5::document as v5;

use super::{ProjectError, ProjectErrorCode, Projection};

impl Projection<'_> {
    /// The drawing of a fitted QR code that prints (`thermalQrResource`, as
    /// `sdk-document.ts:299-311` calls it), which the page then uses: its
    /// hash.
    pub(super) fn fitted_qr(
        &mut self,
        index: usize,
        common: &v5::Common,
        data: &str,
        level: ElementErrorCorrection,
        quiet_zone: i64,
        colour: Option<&ColorRef>,
    ) -> Result<String, ProjectError> {
        let range = self.error(ProjectErrorCode::OutOfRange, Some(index));
        let level = match level {
            ElementErrorCorrection::L => EcLevel::L,
            ElementErrorCorrection::M => EcLevel::M,
            ElementErrorCorrection::Q => EcLevel::Q,
            ElementErrorCorrection::H => EcLevel::H,
        };
        // The quiet zone v5 holds, as for a native code.
        let margin = u8::try_from(quiet_zone).map_err(|_| range)?;
        // Math.round(min(width, height) * dpi / 25400), halves up.
        let side = u128::from(
            common
                .transform
                .width
                .min(common.transform.height)
                .unsigned_abs(),
        );
        let dpi = u128::from(self.output_dpi);
        let dots = u64::try_from((2 * side * dpi + 25_400) / 50_800).map_err(|_| range)?;
        let matrix =
            encode(data, level).map_err(|_| self.error(ProjectErrorCode::Qr, Some(index)))?;
        // Dark ink prints black and light ink nothing, as native codes do.
        let ink = match colour {
            Some(colour) => {
                let hex = self.colour(colour, Some(index))?;
                let channel = |at: usize| u32::from_str_radix(&hex[at..at + 2], 16).unwrap_or(0);
                if 2126 * channel(1) + 7152 * channel(3) + 722 * channel(5) < 1_280_000 {
                    "#000000"
                } else {
                    "#ffffff"
                }
            }
            None => "#000000",
        };
        let svg = svg(&matrix, margin, dots, ink).ok_or_else(|| ProjectError {
            dots: Some(u32::try_from(dots_needed(matrix.size, margin)).unwrap_or(u32::MAX)),
            ..self.error(ProjectErrorCode::QrTooSmall, Some(index))
        })?;
        Ok(self.drawn(svg))
    }
}

/// The fitted QR code's drawing (`thermalQrResource`): `dots` printer dots
/// square, the quiet zone `margin` modules wide, each row's runs of dark
/// modules one rectangle whose edges are snapped to whole dots, in `ink`.
/// `None` when the dots are fewer than the modules and the quiet zone.
pub(super) fn svg(matrix: &Matrix, margin: u8, dots: u64, ink: &str) -> Option<String> {
    use std::fmt::Write as _;
    let snap = Snap::new(matrix.size, margin, dots)?;
    let edge = |index: usize| snap.edge(index);
    let mut path = String::new();
    for y in 0..matrix.size {
        let row = &matrix.modules[y * matrix.size..(y + 1) * matrix.size];
        let top = edge(y);
        let height = edge(y + 1) - top;
        let mut x = 0;
        while x < matrix.size {
            if !row[x] {
                x += 1;
                continue;
            }
            let left = edge(x);
            while x + 1 < matrix.size && row[x + 1] {
                x += 1;
            }
            let width = edge(x + 1) - left;
            let _ = write!(path, "M{left} {top}h{width}v{height}h-{width}z");
            x += 1;
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{dots}\" height=\"{dots}\">\
         <path d=\"{path}\" fill=\"{ink}\"/></svg>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawing_snaps_shared_edges_to_dots() {
        // A 2 by 2 matrix, dark on the diagonal and the top row, with a
        // quiet zone of 1 in 9 dots: edges at 2, 5 and 7.
        let matrix = Matrix {
            size: 2,
            modules: vec![true, true, false, true],
        };
        assert_eq!(
            svg(&matrix, 1, 9, "#000000").unwrap(),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\">\
             <path d=\"M2 2h5v3h-5zM5 5h2v2h-2z\" fill=\"#000000\"/></svg>"
        );
        assert_eq!(dots_needed(matrix.size, 1), 4);
        assert!(svg(&matrix, 1, 3, "#000000").is_none());
        assert!(svg(&matrix, 1, 4, "#000000").is_some());
    }
}
