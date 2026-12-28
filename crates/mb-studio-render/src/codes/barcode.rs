// SPDX-License-Identifier: AGPL-3.0-or-later
//! v5's barcode encoders (`v5/render.rs`, `barcode`), which v5 and the scene
//! both call (story E4-08), so that the two draw the same bars until C2.
//! Code 128 comes from the barcoders crate in its character set B; Code 39,
//! EAN-13 and UPC-A are v5's own. The error texts are v5's, which its
//! `render.barcode` errors carry.

use std::fmt;

/// The barcode types v5 draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Symbology {
    Code128,
    Code39,
    Ean13,
    UpcA,
}

/// Why a barcode's data has no bars: v5's text for it, such as `expected 13
/// digits`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BarcodeError(pub(crate) String);

impl fmt::Display for BarcodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The modules of the data's barcode, left to right, `true` for a bar, each
/// one module wide, as v5 draws them.
pub(crate) fn modules(symbology: Symbology, data: &str) -> Result<Vec<bool>, BarcodeError> {
    match symbology {
        Symbology::Code39 => code39(data),
        Symbology::Ean13 => ean(data, 13),
        Symbology::UpcA => ean(data, 12),
        Symbology::Code128 => Ok(barcoders::sym::code128::Code128::new(format!("Ɓ{data}"))
            .map_err(|e| BarcodeError(e.to_string()))?
            .encode()
            .into_iter()
            .map(|x| x != 0)
            .collect()),
    }
}

fn code39(data: &str) -> Result<Vec<bool>, BarcodeError> {
    const CHARS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%*";
    const PAT: [u16; 44] = [
        0x034, 0x121, 0x061, 0x160, 0x031, 0x130, 0x070, 0x025, 0x124, 0x064, 0x109, 0x049, 0x148,
        0x019, 0x118, 0x058, 0x00d, 0x10c, 0x04c, 0x01c, 0x103, 0x043, 0x142, 0x013, 0x112, 0x052,
        0x007, 0x106, 0x046, 0x016, 0x181, 0x0c1, 0x1c0, 0x091, 0x190, 0x0d0, 0x085, 0x184, 0x0c4,
        0x094, 0x0a8, 0x0a2, 0x08a, 0x02a,
    ];
    let full = format!("*{}*", data.to_ascii_uppercase());
    let mut out = Vec::new();
    for (ch_i, ch) in full.chars().enumerate() {
        let idx = CHARS
            .find(ch)
            .ok_or_else(|| BarcodeError(format!("unsupported Code 39 character {ch}")))?;
        let p = PAT[idx];
        for i in 0..9 {
            let wide = p & (1 << (8 - i)) != 0;
            let black = i % 2 == 0;
            out.extend(std::iter::repeat_n(black, if wide { 3 } else { 1 }))
        }
        if ch_i + 1 < full.len() {
            out.push(false)
        }
    }
    Ok(out)
}

fn ean(data: &str, len: usize) -> Result<Vec<bool>, BarcodeError> {
    if data.len() != len || !data.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BarcodeError(format!("expected {len} digits")));
    }
    let digits: Vec<_> = data.bytes().map(|b| (b - b'0') as usize).collect();
    let check: usize = digits[..len - 1]
        .iter()
        .rev()
        .enumerate()
        .map(|(i, d)| d * if i % 2 == 0 { 3 } else { 1 })
        .sum();
    if (10 - check % 10) % 10 != digits[len - 1] {
        return Err(BarcodeError("check digit mismatch".into()));
    }
    const L: [&str; 10] = [
        "0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011",
        "0110111", "0001011",
    ];
    const G: [&str; 10] = [
        "0100111", "0110011", "0011011", "0100001", "0011101", "0111001", "0000101", "0010001",
        "0001001", "0010111",
    ];
    const R: [&str; 10] = [
        "1110010", "1100110", "1101100", "1000010", "1011100", "1001110", "1010000", "1000100",
        "1001000", "1110100",
    ];
    const PAR: [&str; 10] = [
        "LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL",
        "LGGLGL",
    ];
    let (first, left, right) = if len == 13 {
        (digits[0], &digits[1..7], &digits[7..])
    } else {
        (0, &digits[..6], &digits[6..])
    };
    let mut s = "101".to_string();
    for (i, &d) in left.iter().enumerate() {
        s.push_str(if len == 13 && PAR[first].as_bytes()[i] == b'G' {
            G[d]
        } else {
            L[d]
        })
    }
    s.push_str("01010");
    for &d in right {
        s.push_str(R[d])
    }
    s.push_str("101");
    Ok(s.bytes().map(|b| b == b'1').collect())
}

#[cfg(test)]
mod tests {
    use super::{BarcodeError, Symbology, modules};

    fn bits(modules: &[bool]) -> String {
        modules
            .iter()
            .map(|&bar| if bar { '1' } else { '0' })
            .collect()
    }

    /// Each symbology's bars, and v5's texts for data it cannot encode.
    #[test]
    fn the_bars_and_the_refusals_are_v5_s() {
        assert_eq!(
            bits(&modules(Symbology::Ean13, "5901234123457").unwrap()),
            "10100010110100111011001100100110111101001110101010110011011011001000010101110010011101000100101"
        );
        assert_eq!(
            bits(&modules(Symbology::UpcA, "036000291452").unwrap()),
            "10100011010111101010111100011010001101000110101010110110011101001100110101110010011101101100101"
        );
        // `*MB-42*`: each character three wide elements of three modules and
        // six narrow of one, and a light module after each but the last.
        assert_eq!(
            modules(Symbology::Code39, "mb-42").unwrap().len(),
            7 * 16 - 1
        );
        assert_eq!(
            modules(Symbology::Code128, "42").unwrap().len(),
            4 * 11 + 13
        );
        let refused = |symbology, data| modules(symbology, data).unwrap_err();
        assert_eq!(
            refused(Symbology::Ean13, "590123412345"),
            BarcodeError("expected 13 digits".into())
        );
        assert_eq!(
            refused(Symbology::UpcA, "036000291453").to_string(),
            "check digit mismatch"
        );
        assert_eq!(
            refused(Symbology::Code39, "a{b").to_string(),
            "unsupported Code 39 character {"
        );
        assert!(!refused(Symbology::Code128, "é").to_string().is_empty());
    }
}
