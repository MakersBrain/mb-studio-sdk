// SPDX-License-Identifier: AGPL-3.0-or-later
//! The fitted QR code the editor prints (`engine/thermal-qr.ts:15-40`): the
//! QR code of the npm `qrcode` package, which the editor's `encodeQr` calls
//! (`core/codes/encoders.ts:8-16`), drawn as an SVG whose modules are
//! snapped to printer dots.
//!
//! [`encode`] ports qrcode 1.5.4's choices exactly, so that the printer
//! draws the modules the editor's canvas shows: its segmentation of the data
//! (`lib/core/segments.js`, Kanji off, as the editor never turns it on),
//! with the shortest path of its graph found as `dijkstrajs` 1.0.3 finds it,
//! ties included; its version, the smallest that holds the segments, first
//! estimated from the raw segments as `createSymbol` does
//! (`lib/core/qrcode.js:378-401`); and its mask, the lowest of its own
//! penalty scores (`lib/core/mask-pattern.js`), the first on a tie. The bit
//! stream, the error correction and the placement of the modules are the
//! standard's, which the `qrcode` crate already writes for v5's native QR
//! codes. The crate's own choices of segments and mask differ from the npm
//! package's, so they are not used here.
//! `fixtures/qr/npm-qrcode.json` holds what the npm package makes of the
//! QR codes of the corpus and the Sheets templates, and of data written at
//! random.

use std::collections::VecDeque;

use qrcode::bits::Bits;
use qrcode::canvas::{Canvas, MaskPattern};
use qrcode::{EcLevel, Version};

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
            dots: Some(u32::try_from(dots_needed(&matrix, margin)).unwrap_or(u32::MAX)),
            ..self.error(ProjectErrorCode::QrTooSmall, Some(index))
        })?;
        Ok(self.drawn(svg))
    }
}

/// The modules of a QR code, row by row, `true` for dark.
pub(super) struct Matrix {
    /// Modules per side.
    pub size: usize,
    pub modules: Vec<bool>,
}

/// Why [`encode`] made no QR code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QrError {
    /// No data: `encodeQr` refuses it.
    Empty,
    /// More data than version 40 holds at the level.
    TooLong,
}

/// The npm package's modes, without Kanji.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Numeric,
    Alphanumeric,
    Byte,
}

impl Mode {
    /// The mode a character's run takes (`lib/core/regex.js`).
    fn of(character: char) -> Self {
        match character {
            '0'..='9' => Self::Numeric,
            'A'..='Z' | ' ' | '$' | '%' | '*' | '+' | '-' | '.' | '/' | ':' => Self::Alphanumeric,
            _ => Self::Byte,
        }
    }

    /// The bits of the character count (`Mode.getCharCountIndicator`).
    fn count_bits(self, version: i16) -> usize {
        let index = if version < 10 {
            0
        } else if version < 27 {
            1
        } else {
            2
        };
        match self {
            Self::Numeric => [10, 12, 14][index],
            Self::Alphanumeric => [9, 11, 13][index],
            Self::Byte => [8, 16, 16][index],
        }
    }

    /// The bits of `length` characters, or bytes in byte mode, without the
    /// header (`getBitsLength` of each mode's data).
    fn data_bits(self, length: usize) -> usize {
        match self {
            Self::Numeric => {
                10 * (length / 3)
                    + match length % 3 {
                        0 => 0,
                        rest => rest * 3 + 1,
                    }
            }
            Self::Alphanumeric => 11 * (length / 2) + 6 * (length % 2),
            Self::Byte => length * 8,
        }
    }
}

/// A segment of the data: a range of its bytes and the mode it is written
/// in. Its `getLength()` is the range's length, since numeric and
/// alphanumeric characters are one byte each.
#[derive(Debug, Clone, Copy)]
struct Segment {
    start: usize,
    end: usize,
    mode: Mode,
}

impl Segment {
    fn length(self) -> usize {
        self.end - self.start
    }
}

/// The data bits of `version` at `level`: its data codewords times 8.
fn capacity(version: i16, level: EcLevel) -> usize {
    Bits::new(Version::Normal(version))
        .max_len(level)
        .unwrap_or(0)
}

/// The runs of the data's characters of one mode each, in order
/// (`getSegmentsFromString`).
fn runs(data: &str) -> Vec<Segment> {
    let mut runs: Vec<Segment> = Vec::new();
    for (start, character) in data.char_indices() {
        let mode = Mode::of(character);
        let end = start + character.len_utf8();
        match runs.last_mut() {
            Some(last) if last.mode == mode => last.end = end,
            _ => runs.push(Segment { start, end, mode }),
        }
    }
    runs
}

/// The smallest version that holds the segments (`getBestVersionForData`).
fn best_version(segments: &[Segment], level: EcLevel) -> Option<i16> {
    match segments {
        [] => Some(1),
        [segment] => (1..=40).find(|&version| {
            let usable =
                capacity(version, level).saturating_sub(4 + segment.mode.count_bits(version));
            let fits = match segment.mode {
                Mode::Numeric => usable * 3 / 10,
                Mode::Alphanumeric => usable * 2 / 11,
                Mode::Byte => usable / 8,
            };
            segment.length() <= fits
        }),
        _ => (1..=40).find(|&version| {
            let bits: usize = segments
                .iter()
                .map(|segment| {
                    4 + segment.mode.count_bits(version) + segment.mode.data_bits(segment.length())
                })
                .sum();
            bits <= capacity(version, level)
        }),
    }
}

/// The segments `Segments.fromString` chooses for `version`: each run may
/// also be written in the wider modes, and the cheapest path through them
/// wins, found as `buildGraph` weighs the edges and `dijkstrajs` walks them.
fn optimal_segments(data: &str, version: i16) -> Vec<Segment> {
    let runs = runs(data);
    // The nodes of each run (`buildNodes`), then start (0) and end (last).
    let groups: Vec<Vec<Segment>> = runs
        .iter()
        .map(|run| {
            let modes: &[Mode] = match run.mode {
                Mode::Numeric => &[Mode::Numeric, Mode::Alphanumeric, Mode::Byte],
                Mode::Alphanumeric => &[Mode::Alphanumeric, Mode::Byte],
                Mode::Byte => &[Mode::Byte],
            };
            modes.iter().map(|&mode| Segment { mode, ..*run }).collect()
        })
        .collect();
    let mut nodes: Vec<Option<Segment>> = vec![None];
    let mut first = Vec::with_capacity(groups.len());
    for group in &groups {
        first.push(nodes.len());
        nodes.extend(group.iter().copied().map(Some));
    }
    let end = nodes.len();
    nodes.push(None);
    let mut edges: Vec<Vec<(usize, usize)>> = vec![Vec::new(); nodes.len()];
    // Each node's `lastCount`, which `buildGraph` changes as it goes.
    let mut last_count = vec![0usize; nodes.len()];
    let mut previous: Vec<usize> = vec![0];
    for (group, &offset) in groups.iter().zip(&first) {
        let current: Vec<usize> = (offset..offset + group.len()).collect();
        for &key in &current {
            let node = nodes[key].unwrap_or(Segment {
                start: 0,
                end: 0,
                mode: Mode::Byte,
            });
            for &from in &previous {
                let weight = match nodes[from] {
                    Some(before) if before.mode == node.mode => {
                        let count = last_count[from];
                        let weight =
                            node.mode.data_bits(count + node.length()) - node.mode.data_bits(count);
                        last_count[from] += node.length();
                        weight
                    }
                    before => {
                        if before.is_some() {
                            last_count[from] = node.length();
                        }
                        node.mode.data_bits(node.length()) + 4 + node.mode.count_bits(version)
                    }
                };
                edges[from].push((key, weight));
            }
        }
        previous = current;
    }
    for &from in &previous {
        edges[from].push((end, 0));
    }
    // `single_source_shortest_paths`: a queue kept sorted by cost, new
    // entries after those of the same cost, and every popped entry relaxed
    // again, stale or not.
    let mut costs: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut predecessors: Vec<Option<usize>> = vec![None; nodes.len()];
    costs[0] = Some(0);
    let mut queue: VecDeque<(usize, usize)> = VecDeque::from([(0, 0)]);
    while let Some((from, cost)) = queue.pop_front() {
        for &(to, weight) in &edges[from] {
            let total = cost + weight;
            if costs[to].is_none_or(|known| known > total) {
                costs[to] = Some(total);
                let at = queue.partition_point(|&(_, queued)| queued <= total);
                queue.insert(at, (to, total));
                predecessors[to] = Some(from);
            }
        }
    }
    let mut path = Vec::new();
    let mut current = predecessors[end];
    while let Some(key) = current {
        if let Some(segment) = nodes[key] {
            path.push(segment);
        }
        current = predecessors[key];
    }
    path.reverse();
    // `mergeSegments`: neighbours of one mode become one segment.
    let mut merged: Vec<Segment> = Vec::with_capacity(path.len());
    for segment in path {
        match merged.last_mut() {
            Some(last) if last.mode == segment.mode => last.end = segment.end,
            _ => merged.push(segment),
        }
    }
    merged
}

/// The npm package's penalty of a masked symbol (`getPenaltyN1` to `N4`).
fn penalty(size: usize, dark: &[bool]) -> usize {
    let at = |row: usize, column: usize| dark[row * size + column];
    let mut points = 0;
    // N1: runs of five or more of one colour, in rows and columns.
    for line in 0..size {
        for along_row in [true, false] {
            let mut run = 0;
            let mut last = None;
            for position in 0..size {
                let module = if along_row {
                    at(line, position)
                } else {
                    at(position, line)
                };
                if last == Some(module) {
                    run += 1;
                } else {
                    if run >= 5 {
                        points += 3 + (run - 5);
                    }
                    last = Some(module);
                    run = 1;
                }
            }
            if run >= 5 {
                points += 3 + (run - 5);
            }
        }
    }
    // N2: 2 by 2 blocks of one colour.
    for row in 0..size - 1 {
        for column in 0..size - 1 {
            let block = at(row, column);
            if at(row, column + 1) == block
                && at(row + 1, column) == block
                && at(row + 1, column + 1) == block
            {
                points += 3;
            }
        }
    }
    // N3: 1:1:3:1:1 finder-like patterns with four light modules beside.
    for line in 0..size {
        let (mut across, mut down) = (0u16, 0u16);
        for position in 0..size {
            across = ((across << 1) & 0x7ff) | u16::from(at(line, position));
            down = ((down << 1) & 0x7ff) | u16::from(at(position, line));
            if position >= 10 {
                points += 40 * usize::from(matches!(across, 0x5d0 | 0x05d));
                points += 40 * usize::from(matches!(down, 0x5d0 | 0x05d));
            }
        }
    }
    // N4: the share of dark modules, in steps of 5 % from half.
    let total = size * size;
    let darks = dark.iter().filter(|&&module| module).count();
    // ceil(darks * 100 / total / 5), exactly: ceil(20 * darks / total).
    let step = (20 * darks).div_ceil(total);
    points + 10 * step.abs_diff(10)
}

const MASKS: [MaskPattern; 8] = [
    MaskPattern::Checkerboard,
    MaskPattern::HorizontalLines,
    MaskPattern::VerticalLines,
    MaskPattern::DiagonalLines,
    MaskPattern::LargeCheckerboard,
    MaskPattern::Fields,
    MaskPattern::Diamonds,
    MaskPattern::Meadow,
];

fn dark_modules(canvas: Canvas) -> Vec<bool> {
    canvas
        .into_colors()
        .into_iter()
        .map(|colour| colour == qrcode::Color::Dark)
        .collect()
}

/// What qrcode 1.5.4's `QRCode.create(data, { errorCorrectionLevel })`
/// makes of the data, with the mask it chose.
fn symbol(data: &str, level: EcLevel) -> Result<(i16, usize, Matrix), QrError> {
    if data.is_empty() {
        return Err(QrError::Empty);
    }
    let estimate = best_version(&runs(data), level).unwrap_or(40);
    let segments = optimal_segments(data, estimate);
    let version = best_version(&segments, level).ok_or(QrError::TooLong)?;
    let mut bits = Bits::new(Version::Normal(version));
    for segment in &segments {
        let bytes = &data.as_bytes()[segment.start..segment.end];
        match segment.mode {
            Mode::Numeric => bits.push_numeric_data(bytes),
            Mode::Alphanumeric => bits.push_alphanumeric_data(bytes),
            Mode::Byte => bits.push_byte_data(bytes),
        }
        .map_err(|_| QrError::TooLong)?;
    }
    bits.push_terminator(level).map_err(|_| QrError::TooLong)?;
    let (blocks, correction) =
        qrcode::ec::construct_codewords(&bits.into_bytes(), Version::Normal(version), level)
            .map_err(|_| QrError::TooLong)?;
    let mut canvas = Canvas::new(Version::Normal(version), level);
    canvas.draw_all_functional_patterns();
    canvas.draw_data(&blocks, &correction);
    let size = usize::try_from(Version::Normal(version).width()).unwrap_or(0);
    let mut best: Option<(usize, usize, Vec<bool>)> = None;
    for (index, mask) in MASKS.into_iter().enumerate() {
        let mut masked = canvas.clone();
        masked.apply_mask(mask);
        let modules = dark_modules(masked);
        let score = penalty(size, &modules);
        if best.as_ref().is_none_or(|(lowest, _, _)| score < *lowest) {
            best = Some((score, index, modules));
        }
    }
    let (_, mask, modules) = best.ok_or(QrError::TooLong)?;
    Ok((version, mask, Matrix { size, modules }))
}

/// The modules the editor's `encodeQr` gives for the data at the level.
pub(super) fn encode(data: &str, level: EcLevel) -> Result<Matrix, QrError> {
    symbol(data, level).map(|(_, _, matrix)| matrix)
}

/// The fitted QR code's drawing (`thermalQrResource`): `dots` printer dots
/// square, the quiet zone `margin` modules wide, each row's runs of dark
/// modules one rectangle whose edges are snapped to whole dots, in `ink`.
/// `None` when the dots are fewer than the modules and the quiet zone.
pub(super) fn svg(matrix: &Matrix, margin: u8, dots: u64, ink: &str) -> Option<String> {
    use std::fmt::Write as _;
    // At most 177 modules and 510 of quiet zone, times at most 2^64 dots:
    // no sum or product here overflows a u128.
    let size = u128::try_from(matrix.size).ok()?;
    let (margin, dots) = (u128::from(margin), u128::from(dots));
    let total = size + 2 * margin;
    if dots < total {
        return None;
    }
    // Math.round(((i + margin) * dots) / total), halves up, exactly.
    let edge = |index: usize| {
        let index = u128::try_from(index).unwrap_or(0);
        (2 * (index + margin) * dots + total) / (2 * total)
    };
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

/// The dots a fitted QR code needs: its modules and quiet zone, one dot
/// each.
pub(super) fn dots_needed(matrix: &Matrix, margin: u8) -> u64 {
    u64::try_from(matrix.size)
        .unwrap_or(u64::MAX)
        .saturating_add(2 * u64::from(margin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use sha2::{Digest, Sha256};

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../../fixtures/qr/npm-qrcode.json")).unwrap()
    }

    fn level(text: &str) -> EcLevel {
        match text {
            "L" => EcLevel::L,
            "M" => EcLevel::M,
            "Q" => EcLevel::Q,
            _ => EcLevel::H,
        }
    }

    fn segments_text(segments: &[Segment]) -> String {
        segments
            .iter()
            .map(|segment| {
                let letter = match segment.mode {
                    Mode::Numeric => 'N',
                    Mode::Alphanumeric => 'A',
                    Mode::Byte => 'B',
                };
                format!("{letter}{}", segment.length())
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Every case of the fixture: the same version, mask, segments and
    /// modules as the npm package, or the same refusal.
    #[test]
    fn the_codes_are_the_npm_package_s() {
        let fixture = fixture();
        let mut cases = 0;
        let mut problems = Vec::new();
        for group in ["documents", "levels", "random"] {
            for case in fixture[group].as_array().unwrap() {
                cases += 1;
                let data = case["data"].as_str().unwrap();
                let level = level(case["errorCorrection"].as_str().unwrap());
                let short: String = data.chars().take(40).collect();
                let name = format!("{group} {short:?} {level:?}");
                match symbol(data, level) {
                    Err(error) => {
                        if case.get("error").is_none() {
                            problems.push(format!("{name}: refused, {error:?}"));
                        }
                    }
                    Ok((version, mask, matrix)) => {
                        let bits: String = matrix
                            .modules
                            .iter()
                            .map(|&dark| if dark { '1' } else { '0' })
                            .collect();
                        let hash = format!("{:x}", Sha256::digest(bits.as_bytes()));
                        let estimate = best_version(&runs(data), level).unwrap_or(40);
                        let got = (
                            i64::from(version),
                            mask as i64,
                            segments_text(&optimal_segments(data, estimate)),
                            hash,
                        );
                        let expected = (
                            case["version"].as_i64().unwrap_or(-1),
                            case["mask"].as_i64().unwrap_or(-1),
                            case["segments"].as_str().unwrap_or("").to_owned(),
                            case["modules"].as_str().unwrap_or("").to_owned(),
                        );
                        if got != expected {
                            problems.push(format!("{name}: {got:?}, npm {expected:?}"));
                        }
                    }
                }
            }
        }
        assert!(cases > 200, "{cases} cases");
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn no_data_is_refused() {
        assert_eq!(encode("", EcLevel::M).err(), Some(QrError::Empty));
    }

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
        assert_eq!(dots_needed(&matrix, 1), 4);
        assert!(svg(&matrix, 1, 3, "#000000").is_none());
        assert!(svg(&matrix, 1, 4, "#000000").is_some());
    }
}
