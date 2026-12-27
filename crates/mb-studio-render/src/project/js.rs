// SPDX-License-Identifier: AGPL-3.0-or-later
//! The JavaScript number handling the editor's drawings rely on, ported
//! exactly: `Math.round`, `String(number)` and the drawings' `n`
//! (`engine/thermal-svg.ts:96-98`), so that the projection writes the same
//! SVG text as the editor.

/// `Math.round`: the nearest integer, a half rounded up (towards +∞), and
/// minus zero for a number in [-0.5, -0], as ECMAScript specifies.
pub(super) fn round(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let floor = value.floor();
    // value - floor is exact for every finite f64.
    let rounded = if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    };
    if rounded == 0.0 && value.is_sign_negative() {
        -0.0
    } else {
        rounded
    }
}

/// A number as `String(number)` writes it (ECMA-262, Number::toString with
/// radix 10), `NaN`, `Infinity` and `-Infinity` included: the editor writes
/// them into a drawing as they come, and so does the projection.
///
/// The digits come from `serde_json`, which writes the shortest digits that
/// read back to the same number with Ryu and, as ECMAScript requires, the
/// closest of them. Rust's own `{}` rounds a tie up instead, so it is not
/// used. Only the layout is ECMAScript's here.
pub(super) fn number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    let Some(ryu) = serde_json::Number::from_f64(value.abs()).filter(|_| value != 0.0) else {
        return "0".to_owned();
    };
    let sign = if value < 0.0 { "-" } else { "" };
    let ryu = ryu.to_string();
    let (mantissa, exponent) = match ryu.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (
            mantissa,
            exponent.trim_start_matches('+').parse::<i32>().unwrap_or(0),
        ),
        None => (ryu.as_str(), 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    // value = 0.digits × 10^n, with digits free of leading and trailing
    // zeros: ECMAScript's s (the digits), k (their number) and n.
    let mut digits = format!("{whole}{fraction}");
    let mut n = i32::try_from(whole.len()).unwrap_or(0) + exponent;
    while digits.len() > 1 && digits.starts_with('0') {
        digits.remove(0);
        n -= 1;
    }
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let k = i32::try_from(digits.len()).unwrap_or(0);
    let zeros = |count: i32| "0".repeat(usize::try_from(count).unwrap_or(0));
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", zeros(n - k))
    } else if 0 < n && n <= 21 {
        let (whole, fraction) = digits.split_at(usize::try_from(n).unwrap_or(0));
        format!("{whole}.{fraction}")
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", zeros(-n))
    } else {
        let sign = if n - 1 < 0 { '-' } else { '+' };
        let power = (n - 1).abs();
        let (first, rest) = digits.split_at(1);
        if rest.is_empty() {
            format!("{first}e{sign}{power}")
        } else {
            format!("{first}.{rest}e{sign}{power}")
        }
    };
    format!("{sign}{body}")
}

/// The drawings' `n`: the number rounded to three decimals, as
/// `String(Math.round(value * 1000) / 1000)`. As in JavaScript, a number
/// whose thousandfold overflows, above about 1.8e305 in magnitude, is
/// written `Infinity` or `-Infinity`, and `NaN` stays `NaN`.
pub(super) fn n(value: f64) -> String {
    number(round(value * 1000.0) / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_round_rounds_a_half_up() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(0.499_999_999_999_999_94), 0.0);
        assert!(round(-0.2).is_sign_negative());
    }

    #[test]
    fn numbers_are_written_as_ecmascript_writes_them() {
        for (value, text) in [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (-12.5, "-12.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1e21, "1e+21"),
            (1.5e21, "1.5e+21"),
            (123_456_789_012_345_680_000.0, "123456789012345680000"),
            (0.000_001, "0.000001"),
            (0.000_000_1, "1e-7"),
            (1.25e-7, "1.25e-7"),
            (608_621_664_822_954.2, "608621664822954.2"),
            (f64::MAX, "1.7976931348623157e+308"),
            (5e-324, "5e-324"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
        ] {
            assert_eq!(number(value), text, "{value}");
        }
    }

    #[test]
    fn n_keeps_three_decimals() {
        assert_eq!(n(11.6), "11.6");
        assert_eq!(n(12.0 - 0.4), "11.6");
        assert_eq!(n(0.4948694153108746 * 12.0), "5.938");
        assert_eq!(n(-0.0001), "0");
        assert_eq!(n(2.0005), "2.001");
        assert_eq!(n(5e-324), "0");
        // What node writes for `String(Math.round(v * 1000) / 1000)`.
        assert_eq!(n(1.7e305), "1.7e+305");
        assert_eq!(n(-1.7e305), "-1.7e+305");
        assert_eq!(n(1e306), "Infinity");
        assert_eq!(n(-1e306), "-Infinity");
        assert_eq!(n(f64::MAX), "Infinity");
        assert_eq!(n(f64::NAN), "NaN");
        assert_eq!(n(f64::INFINITY), "Infinity");
        assert_eq!(n(f64::NEG_INFINITY), "-Infinity");
    }
}
