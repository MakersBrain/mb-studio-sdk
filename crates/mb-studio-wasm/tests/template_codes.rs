// SPDX-License-Identifier: AGPL-3.0-or-later
//! `mb_studio_render::template::TemplateError::code` (story E3-03) is the
//! code of the wire error this crate gives for the same failure, so a caller
//! of the v6 template functions reports the engine's `template.*` error.
use std::collections::BTreeMap;

use mb_studio_render::template::{self, Context};
use mb_studio_wasm::evaluate_template_context_json;

#[test]
fn each_template_error_has_the_code_of_the_engine_error() {
    let long = "x".repeat(1_000_001);
    let cases = [
        ("{{name", "{}", "template.unclosed"),
        ("{{name}}", "{}", "template.unknown_field"),
        (
            "{{name | shout}}",
            r#"{"name":"Ada"}"#,
            "template.unknown_transform",
        ),
        (long.as_str(), "{}", "template.too_large"),
        (
            "{{name | number:2}}",
            r#"{"name":"Ada"}"#,
            "template.invalid_value",
        ),
    ];
    for (source, fields, code) in cases {
        let record: BTreeMap<String, String> = serde_json::from_str(fields).unwrap();
        let context = Context {
            fields: &record,
            locale: "en",
            current_date: "1970-01-01",
        };
        let rust = template::evaluate_with_context(source, context).unwrap_err();
        let engine =
            evaluate_template_context_json(source, fields, "en", "1970-01-01").unwrap_err();
        assert_eq!(rust.code(), code);
        assert_eq!(engine.code().as_str(), code);
    }
}
