// SPDX-License-Identifier: AGPL-3.0-or-later
//! Template expressions, `{{field | transform}}`, for any document version
//! (story E3-03, E2 question 2).
//!
//! The evaluator came from `v5/template.rs` unchanged, but for its error's
//! hand-written `Display` (the same texts), so that it builds with the
//! `model` feature alone; `v5::template` re-exports it under the names the
//! v5 code and `mb-studio-wasm` use. It agrees with mb-studio's TypeScript
//! evaluator (`core/template/evaluate.ts`) on every case of
//! `fixtures/template/corpus.json`, error texts included.
//!
//! With the `model` feature the module also evaluates v6 documents, as
//! mb-studio's TypeScript functions do for the v4 model, which E3 deletes:
//! [`materialize`] fills a copy of a document with one record after
//! computing its derived columns ([`resolve_record`]) and reads its copy
//! count ([`quantity`]), and [`fields`] lists the fields the document's
//! expressions read. `fixtures/template/v6-documents.json` holds the cases
//! that show they give what the TypeScript gives. [`plan_zone_batch`] and
//! [`materialize_zone_batch`] place records in the zones of a page, as the v5
//! code places them in a v5 label's (story E3-04).
use std::collections::BTreeMap;
use std::fmt;

#[cfg(feature = "model")]
mod document;
#[cfg(feature = "model")]
pub use document::{
    DerivedColumn, Fields, MaterializeError, Materialized, Options, Quantity, fields, fill_story,
    materialize, placeholder_fields, quantity, resolve_derived, resolve_record,
    resolve_record_lenient,
};
#[cfg(feature = "model")]
mod zones;
#[cfg(feature = "model")]
pub use zones::{
    BatchPlacement, MAX_BATCH_ELEMENTS, MAX_BATCH_PAGES, MAX_BATCH_RECORDS, ZoneBatchError,
    ZoneBatchPlan, materialize_zone_batch, plan_zone_batch,
};

/// Why a template does not evaluate. The texts are those of mb-studio's
/// TypeScript evaluator, which quote the field, transform or value at fault;
/// [`code`](Self::code) gives the engine's `template.*` code, whose wire
/// error quotes nothing.
#[derive(Debug, PartialEq)]
pub enum TemplateError {
    /// `{{` without a later `}}`.
    Unclosed,
    /// A field the record does not have, without `default:` or `if-empty:`.
    Field(String),
    /// A transform the evaluator does not know, or with the wrong arguments.
    Transform(String),
    /// A template, or its result, over 1,000,000 bytes; with the `model`
    /// feature, also a v6 value over what its document can hold.
    Limit,
    /// A value that `number:`, `decimals:` or `date:` cannot read.
    Value(String),
}

impl TemplateError {
    /// The code of the engine's wire error for this error, as `mb-studio-wasm`
    /// reports it: `template.unclosed`, `template.unknown_field`,
    /// `template.unknown_transform`, `template.too_large` or
    /// `template.invalid_value`.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unclosed => "template.unclosed",
            Self::Field(_) => "template.unknown_field",
            Self::Transform(_) => "template.unknown_transform",
            Self::Limit => "template.too_large",
            Self::Value(_) => "template.invalid_value",
        }
    }
}

impl fmt::Display for TemplateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unclosed => formatter.write_str("unclosed expression"),
            Self::Field(field) => write!(formatter, "unknown field: {field}"),
            Self::Transform(transform) => write!(formatter, "unknown transform: {transform}"),
            Self::Limit => formatter.write_str("template limit exceeded"),
            Self::Value(value) => write!(formatter, "invalid numeric/date value: {value}"),
        }
    }
}

impl std::error::Error for TemplateError {}

/// What a template is evaluated against.
pub struct Context<'a> {
    /// The record's fields by name.
    pub fields: &'a BTreeMap<String, String>,
    /// The locale of `number:` and `decimals:`: one that starts with `fr`
    /// writes a decimal comma.
    pub locale: &'a str,
    /// The value of `{{@date}}`, `YYYY-MM-DD`.
    pub current_date: &'a str,
}

/// `input` with every expression replaced by its value, in the `en` locale
/// with `{{@date}}` as `1970-01-01`.
///
/// # Errors
///
/// A [`TemplateError`] for the first expression that does not evaluate.
pub fn evaluate(input: &str, fields: &BTreeMap<String, String>) -> Result<String, TemplateError> {
    evaluate_with_context(
        input,
        Context {
            fields,
            locale: "en",
            current_date: "1970-01-01",
        },
    )
}
/// `input` with every expression replaced by its value in `context`.
///
/// # Errors
///
/// A [`TemplateError`] for the first expression that does not evaluate.
pub fn evaluate_with_context(input: &str, context: Context<'_>) -> Result<String, TemplateError> {
    let mut out = String::new();
    let mut copied = 0;
    for (range, value) in expressions(input, context)? {
        out.push_str(&input[copied..range.start]);
        out.push_str(&value);
        copied = range.end;
    }
    out.push_str(&input[copied..]);
    Ok(out)
}
/// Checks that every `{{...}}` expression of `source` parses, without
/// evaluating it, as [`validate`](crate::model::validate) checks a story's
/// text (rule 8): [`TemplateError::Unclosed`] for a `{{` without a later
/// `}}`, and [`TemplateError::Transform`], with an empty name, for a
/// transform that one of the evaluators refuses. The engine's `measureText`
/// checks a story it lays out without a record so (story E4-14).
///
/// # Errors
///
/// The first expression that does not parse, as above.
#[cfg(feature = "model")]
pub fn check_expressions(source: &str) -> Result<(), TemplateError> {
    use crate::model::expression::{ExpressionError, check_template};
    check_template(source).map_err(|error| match error {
        ExpressionError::Unclosed => TemplateError::Unclosed,
        ExpressionError::Transform => TemplateError::Transform(String::new()),
    })
}

/// Every `{{...}}` expression in `input`, as its byte range there and its value, in order.
/// The text between them is copied unchanged, so a caller can map positions in the input
/// (such as the boundaries of styled text runs) to positions in the output.
///
/// # Errors
///
/// A [`TemplateError`] for the first expression that does not evaluate.
pub fn expressions(
    input: &str,
    context: Context<'_>,
) -> Result<Vec<(std::ops::Range<usize>, String)>, TemplateError> {
    if input.len() > 1_000_000 {
        return Err(TemplateError::Limit);
    };
    let mut found = Vec::new();
    let mut output_len = 0usize;
    let mut offset = 0;
    while let Some(a) = input[offset..].find("{{") {
        let start = offset + a;
        let after = &input[start + 2..];
        let b = after.find("}}").ok_or(TemplateError::Unclosed)?;
        let parts: Vec<_> = after[..b].split('|').map(str::trim).collect();
        let mut value = if parts[0] == "@date" {
            context.current_date.to_owned()
        } else {
            match context.fields.get(parts[0]) {
                Some(value) => value.clone(),
                None if parts[1..]
                    .iter()
                    .any(|part| part.starts_with("default:") || part.starts_with("if-empty:")) =>
                {
                    String::new()
                }
                None => return Err(TemplateError::Field(parts[0].into())),
            }
        };
        for f in &parts[1..] {
            value = transform(f, &value, &context)?
        }
        let end = start + 2 + b + 2;
        output_len += start - offset + value.len();
        if output_len > 1_000_000 {
            return Err(TemplateError::Limit);
        }
        found.push((start..end, value));
        offset = end;
    }
    Ok(found)
}
fn transform(f: &str, v: &str, context: &Context<'_>) -> Result<String, TemplateError> {
    Ok(match f {
        "upper" => v.to_uppercase(),
        "lower" => v.to_lowercase(),
        "trim" => v.trim().into(),
        "ascii" => v.chars().filter(|c| c.is_ascii()).collect(),
        _ if f.starts_with("default:") && v.is_empty() => f[8..].trim_matches('"').into(),
        _ if f.starts_with("default:") => v.into(),
        _ if f.starts_with("prefix:") => format!("{}{}", f[7..].trim_matches('"'), v),
        _ if f.starts_with("suffix:") => format!("{}{}", v, f[7..].trim_matches('"')),
        _ if f.starts_with("number:") => {
            let decimals = f[7..]
                .parse::<u8>()
                .map_err(|_| TemplateError::Value(f.into()))?
                .min(9) as usize;
            let mut out = format_decimal(v, decimals)?;
            if context.locale.starts_with("fr") {
                out = out.replace('.', ",")
            }
            out
        }
        _ if f.starts_with("decimals:") => {
            // Up to N decimals: rounds like number:N, then drops trailing zeros and a bare point,
            // so 30.0 prints as 30 while 4.5 keeps its half.
            let decimals = f[9..]
                .parse::<u8>()
                .map_err(|_| TemplateError::Value(f.into()))?
                .min(9) as usize;
            let mut out = format_decimal(v, decimals)?;
            if out.contains('.') {
                let trimmed = out.trim_end_matches('0').trim_end_matches('.');
                out = trimmed.to_string();
            }
            if out == "-0" {
                out = "0".into();
            }
            if context.locale.starts_with("fr") {
                out = out.replace('.', ",")
            }
            out
        }
        _ if f.starts_with("if-empty:") => {
            let p: Vec<_> = f[9..].splitn(2, ':').collect();
            if p.len() != 2 {
                return Err(TemplateError::Transform(f.into()));
            }
            if v.is_empty() {
                p[0].into()
            } else {
                p[1].into()
            }
        }
        _ if f.starts_with("if-eq:") => {
            let p: Vec<_> = f[6..].splitn(3, ':').collect();
            if p.len() != 3 {
                return Err(TemplateError::Transform(f.into()));
            }
            if v == p[0] { p[1].into() } else { p[2].into() }
        }
        _ if f.starts_with("date:") => format_date(v, &f[5..])?,
        _ => return Err(TemplateError::Transform(f.into())),
    })
}
fn format_date(value: &str, pattern: &str) -> Result<String, TemplateError> {
    let p: Vec<_> = value.split('-').collect();
    if p.len() != 3 || p[0].len() != 4 || p[1].len() != 2 || p[2].len() != 2 {
        return Err(TemplateError::Value(value.into()));
    }
    let year = p[0]
        .parse::<u32>()
        .map_err(|_| TemplateError::Value(value.into()))?;
    let month = p[1]
        .parse::<u32>()
        .map_err(|_| TemplateError::Value(value.into()))?;
    let day = p[2]
        .parse::<u32>()
        .map_err(|_| TemplateError::Value(value.into()))?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if day == 0 || day > days {
        return Err(TemplateError::Value(value.into()));
    }
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.next() {
                Some('Y') => out.push_str(p[0]),
                Some('m') => out.push_str(p[1]),
                Some('d') => out.push_str(p[2]),
                Some('%') => out.push('%'),
                _ => return Err(TemplateError::Transform(pattern.into())),
            }
        } else {
            out.push(c)
        }
    }
    Ok(out)
}

/// Decimal formatting without binary floating-point or host-locale behavior.
fn format_decimal(value: &str, decimals: usize) -> Result<String, TemplateError> {
    let normalized = value.trim().replace(',', ".");
    let (negative, unsigned) = normalized
        .strip_prefix('-')
        .map_or((false, normalized.as_str()), |v| (true, v));
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(TemplateError::Value(value.into()));
    }
    let mut whole = whole
        .parse::<u128>()
        .map_err(|_| TemplateError::Value(value.into()))?;
    let mut kept = fraction
        .bytes()
        .take(decimals)
        .map(|b| b - b'0')
        .collect::<Vec<_>>();
    kept.resize(decimals, 0);
    if fraction
        .as_bytes()
        .get(decimals)
        .is_some_and(|digit| *digit >= b'5')
    {
        let mut carry = true;
        for digit in kept.iter_mut().rev() {
            if *digit < 9 {
                *digit += 1;
                carry = false;
                break;
            }
            *digit = 0;
        }
        if carry {
            whole = whole
                .checked_add(1)
                .ok_or_else(|| TemplateError::Value(value.into()))?;
        }
    }
    let sign = if negative && (whole != 0 || kept.iter().any(|v| *v != 0)) {
        "-"
    } else {
        ""
    };
    if decimals == 0 {
        Ok(format!("{sign}{whole}"))
    } else {
        Ok(format!(
            "{sign}{whole}.{}",
            kept.into_iter()
                .map(|v| char::from(b'0' + v))
                .collect::<String>()
        ))
    }
}

#[cfg(all(test, feature = "model"))]
mod tests {
    use super::{TemplateError, check_expressions};

    /// The expressions of a story checked without a record, as `validate`
    /// checks them: an unclosed `{{` and an unknown transform, not a field.
    #[test]
    fn expressions_are_checked_without_a_record() {
        assert_eq!(check_expressions("{{name}} {{@date | date:short}}"), Ok(()));
        assert_eq!(check_expressions("{{name"), Err(TemplateError::Unclosed));
        assert_eq!(
            check_expressions("{{name | shout}}"),
            Err(TemplateError::Transform(String::new()))
        );
    }
}
