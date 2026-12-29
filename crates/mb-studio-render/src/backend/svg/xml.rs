// SPDX-License-Identifier: AGPL-3.0-or-later
//! The text of an SVG: numbers, path data and attribute values.

use std::fmt;

use crate::scene::{PathCommand, Point};

/// A number with at most `places` decimals, without trailing zeros, `0` for
/// a value that is not finite and for a negative zero, so that the same
/// value is always the same text.
#[derive(Debug, Clone, Copy)]
pub(super) struct Decimal {
    pub(super) value: f64,
    pub(super) places: usize,
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.value.is_finite() {
            return f.write_str("0");
        }
        let text = format!("{:.*}", self.places, self.value);
        let text = if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.')
        } else {
            text.as_str()
        };
        f.write_str(if text == "-0" { "0" } else { text })
    }
}

/// A length or a coordinate of the scene, in micrometres, as the SVG's
/// millimetres: to the nanometre, the scene's own precision.
pub(super) fn mm(micrometres: f64) -> Decimal {
    Decimal {
        value: micrometres / 1000.0,
        places: 6,
    }
}

/// A ratio, an opacity or a gradient's offset: to 10^-9, the precision of
/// the ratios of a scene's matrix.
pub(super) fn ratio(value: f64) -> Decimal {
    Decimal { value, places: 9 }
}

/// A point as `x y`, in millimetres.
fn point(out: &mut String, point: Point) {
    out.push_str(&format!("{} {}", mm(point.x), mm(point.y)));
}

/// The path data of `commands`, in millimetres; empty for no command.
pub(super) fn path_data(commands: &[PathCommand]) -> String {
    let mut out = String::new();
    for command in commands {
        match *command {
            PathCommand::MoveTo(to) => {
                out.push('M');
                point(&mut out, to);
            }
            PathCommand::LineTo(to) => {
                out.push('L');
                point(&mut out, to);
            }
            PathCommand::QuadTo(control, to) => {
                out.push('Q');
                point(&mut out, control);
                out.push(' ');
                point(&mut out, to);
            }
            PathCommand::CubicTo(first, second, to) => {
                out.push('C');
                point(&mut out, first);
                out.push(' ');
                point(&mut out, second);
                out.push(' ');
                point(&mut out, to);
            }
            PathCommand::Close => out.push('Z'),
        }
    }
    out
}

/// Whether XML 1.0 can hold `character` at all, even as a character
/// reference: its `Char` production, which leaves out the control
/// characters but tab, line feed and carriage return, and U+FFFE and
/// U+FFFF.
fn is_xml_char(character: char) -> bool {
    matches!(character, '\t' | '\n' | '\r' | '\u{20}'..='\u{fffd}' | '\u{10000}'..)
        && !matches!(character, '\u{fffe}' | '\u{ffff}')
}

/// `text` as the value of an attribute in double quotes: its markup
/// characters escaped, and a tab, line feed or carriage return as a
/// character reference, which an XML parser keeps where it would turn the
/// character itself into a space. `None` when `text` holds a character
/// that XML 1.0 cannot hold, such as U+0000: no SVG can carry it.
pub(super) fn attribute(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if !is_xml_char(character) {
            return None;
        }
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            other => out.push(other),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{Decimal, attribute, mm, path_data, ratio};
    use crate::scene::{PathCommand, Point};

    #[test]
    fn numbers_have_no_trailing_zeros_and_no_negative_zero() {
        assert_eq!(mm(2000.0).to_string(), "2");
        assert_eq!(mm(2000.001).to_string(), "2.000001");
        assert_eq!(mm(-0.0).to_string(), "0");
        assert_eq!(mm(-0.000_4).to_string(), "0");
        assert_eq!(mm(-1500.0).to_string(), "-1.5");
        assert_eq!(mm(f64::NAN).to_string(), "0");
        assert_eq!(mm(1e12).to_string(), "1000000000");
        assert_eq!(ratio(0.25).to_string(), "0.25");
        assert_eq!(
            Decimal {
                value: 7.0,
                places: 0
            }
            .to_string(),
            "7"
        );
    }

    #[test]
    fn path_data_is_in_millimetres() {
        let at = |x: f64, y: f64| Point { x, y };
        let commands = [
            PathCommand::MoveTo(at(1000.0, -2000.0)),
            PathCommand::LineTo(at(3000.5, 4000.0)),
            PathCommand::QuadTo(at(1.0, 2.0), at(3.0, 4.0)),
            PathCommand::CubicTo(at(0.0, 0.0), at(1000.0, 0.0), at(1000.0, 1000.0)),
            PathCommand::Close,
        ];
        assert_eq!(
            path_data(&commands),
            "M1 -2L3.0005 4Q0.001 0.002 0.003 0.004C0 0 1 0 1 1Z"
        );
        assert_eq!(path_data(&[]), "");
    }

    #[test]
    fn attributes_escape_markup_and_refuse_what_xml_cannot_hold() {
        assert_eq!(
            attribute("\"><script>alert('1')</script>&").as_deref(),
            Some("&quot;&gt;&lt;script&gt;alert(&apos;1&apos;)&lt;/script&gt;&amp;")
        );
        assert_eq!(
            attribute("a\tb\nc\rd").as_deref(),
            Some("a&#9;b&#10;c&#13;d")
        );
        assert_eq!(
            attribute("\u{e9} \u{1d11e}").as_deref(),
            Some("\u{e9} \u{1d11e}")
        );
        for refused in ["\u{0}", "a\u{1}b", "\u{1f}", "\u{fffe}", "\u{ffff}"] {
            assert_eq!(attribute(refused), None, "{refused:?}");
        }
        assert_eq!(attribute("\u{7f}\u{85}").as_deref(), Some("\u{7f}\u{85}"));
    }
}
