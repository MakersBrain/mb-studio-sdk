// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `#[wasm_bindgen]` exports of the Studio module: each wraps a plain
//! function of `src/lib.rs` under the name the printer module exports it by
//! today, and throws its `StudioError` as the wire error (`wire`, in
//! `wire.rs`). The PDF import is the PDF module's, in `pdf_bindings.rs`
//! (story E2-38). The `#[wasm_bindgen]` items here are all exported
//! functions: `tests/engine_api.rs` reads them.
use crate::wire::{set, wire};
use wasm_bindgen::prelude::*;

/// A page as `renderMonoPage` returns it and the printer module's `plan`
/// takes it: plain numbers, the packed rows as a `Uint8Array` and the media
/// in micrometres.
fn mono_page_value(page: &super::MonoPage) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "kind", &JsValue::from_str("mono"));
    set(
        &value,
        "width",
        &JsValue::from_f64(f64::from(page.raster.width())),
    );
    set(
        &value,
        "height",
        &JsValue::from_f64(f64::from(page.raster.height())),
    );
    set(&value, "dpi", &JsValue::from_f64(f64::from(page.dpi)));
    set(
        &value,
        "pixels",
        &js_sys::Uint8Array::from(page.raster.bytes()),
    );
    let media = js_sys::Object::new();
    set(
        &media,
        "widthUm",
        &JsValue::from_f64(page.media.width_um as f64),
    );
    set(
        &media,
        "heightUm",
        &JsValue::from_f64(page.media.height_um as f64),
    );
    set(
        &media,
        "continuous",
        &JsValue::from_bool(page.media.continuous),
    );
    set(&value, "media", &media);
    value.into()
}
#[wasm_bindgen(js_name=validateDocument)]
pub fn validate_document(input: &str) -> Result<String, JsValue> {
    super::validate_document_json(input).map_err(wire)
}
/// Keeps a resource's bytes in the module's store under their SHA-256, for
/// documents that name it with an empty `dataBase64` (story E2-35). `bytes`
/// is a `Vec<u8>`, so the block the glue copies the `Uint8Array` into is
/// the block the store keeps, and a put takes the memory of its bytes once
/// (story E2-46).
#[wasm_bindgen(js_name=putResource)]
pub fn put_resource(sha256: &str, media_type: &str, bytes: Vec<u8>) -> Result<(), JsValue> {
    super::put_resource(sha256, media_type, bytes).map_err(wire)
}
/// `Engine.retainResources` (story E2-47): keeps in the module's store only
/// the resources whose SHA-256 is in `keepJson`, a JSON array of 64-digit
/// lower-case hex strings, and drops the others. Throws a `StudioError`,
/// `request.invalid_json`, for other text, and then drops nothing.
#[wasm_bindgen(js_name=retainResources)]
pub fn retain_resources(keep_json: &str) -> Result<(), JsValue> {
    super::retain_resources(keep_json).map_err(wire)
}
/// `Engine.validate`, which the worker host calls (story E2-40): a v6
/// document's bytes against `mb_studio_render::model::validate`, with
/// `optionsJson` `{"container": "flat"}` or `{"container": "package"}`.
/// Returns `{"valid": true, "document": ...}` or `{"valid": false, "errors":
/// [...]}`, the errors wire errors of `document.*` codes. Throws a
/// `StudioError` only for its options: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen]
pub fn validate(json: &[u8], options_json: &str) -> Result<String, JsValue> {
    super::validate_json(json, options_json).map_err(wire)
}
/// JSON `BuildInfo`: package name and version plus the git commit the
/// WebAssembly module was compiled from.
#[wasm_bindgen(js_name=buildInfo)]
pub fn build_info() -> String {
    super::build_info_json()
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=evaluateTemplate)]
pub fn evaluate_template(input: &str, fields_json: &str) -> Result<String, JsValue> {
    super::evaluate_template_json(input, fields_json).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=evaluateTemplateContext)]
pub fn evaluate_template_context(
    input: &str,
    fields_json: &str,
    locale: &str,
    current_date: &str,
) -> Result<String, JsValue> {
    super::evaluate_template_context_json(input, fields_json, locale, current_date).map_err(wire)
}
/// `Engine.evaluate`, which the inline host calls synchronously (story
/// E2-39): a template against a JSON `EvaluationContext` without `now`.
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen]
pub fn evaluate(source: &str, context_json: &str) -> Result<String, JsValue> {
    super::evaluate_json(source, context_json).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=materializeRecord)]
pub fn materialize_record(
    document_json: &str,
    record_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    super::materialize_record_json(document_json, record_json, options_json).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=planZoneBatch)]
pub fn plan_zone_batch(document_json: &str, input_json: &str) -> Result<String, JsValue> {
    super::plan_zone_batch_json(document_json, input_json).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=materializeZoneBatch)]
pub fn materialize_zone_batch(
    document_json: &str,
    records_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    super::materialize_zone_batch_json(document_json, records_json, options_json).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=renderPacked)]
pub fn render_packed(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_packed(input).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=renderPng)]
pub fn render_png(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_png(input).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=measureDocument)]
pub fn measure_document(input: &str) -> Result<String, JsValue> {
    super::measure_document_json(input).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=renderPdf)]
pub fn render_pdf(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_pdf(input).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=renderBatchPdf)]
pub fn render_batch_pdf(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_batch_pdf(input).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=planSheet)]
pub fn plan_sheet(
    plan_input_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    super::plan_sheet_json(plan_input_json, layout_json, options_json).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=buildSheetPdf)]
pub fn build_sheet_pdf(
    documents_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<Vec<u8>, JsValue> {
    super::build_sheet_pdf_json(documents_json, layout_json, options_json).map_err(wire)
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=renderMonoPage, unchecked_return_type = "MonoPage")]
pub fn render_mono_page(input: &str) -> Result<JsValue, JsValue> {
    let page = super::render_mono_page(input).map_err(wire)?;
    Ok(mono_page_value(&page))
}
