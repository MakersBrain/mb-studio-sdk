// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `#[wasm_bindgen]` exports of the Studio module: each wraps a plain
//! function of `src/lib.rs` under the name the printer module exports it by
//! today. `tests/engine_api.rs` reads them.
use wasm_bindgen::prelude::*;

fn set(object: &js_sys::Object, name: &str, value: &JsValue) {
    let _ = js_sys::Reflect::set(object, &JsValue::from_str(name), value);
}

/// An engine error as `docs/engine-api.md` writes it: a plain object with
/// `version` 1, the code, its fixed message and, for `resource.missing`, the
/// field of the data the store lacks.
fn engine_error(code: &str, message: &str, field: Option<&str>) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "version", &JsValue::from_f64(1.0));
    set(&value, "code", &JsValue::from_str(code));
    set(&value, "message", &JsValue::from_str(message));
    if let Some(field) = field {
        let details = js_sys::Object::new();
        set(&details, "field", &JsValue::from_str(field));
        set(&value, "details", &details);
    }
    value.into()
}
fn missing_error(missing: &super::MissingResource) -> JsValue {
    engine_error(
        super::RESOURCE_MISSING,
        super::MissingResource::MESSAGE,
        Some(&missing.field),
    )
}
/// A document function's error: its text as a string, as before the store,
/// or `resource.missing`.
fn call_error(error: super::CallError) -> JsValue {
    match error {
        super::CallError::Text(text) => JsValue::from_str(&text),
        super::CallError::Missing(missing) => missing_error(&missing),
    }
}
/// The `resource.missing` of a materialization or sheet call, which the
/// other errors of those calls do not shape: its field is in `details`.
fn missing_in(code: &str, details: &serde_json::Value) -> Option<JsValue> {
    (code == super::RESOURCE_MISSING).then(|| {
        missing_error(&super::MissingResource {
            field: details["field"].as_str().unwrap_or_default().to_owned(),
        })
    })
}

fn sheet_error(error: super::SheetApiError) -> JsValue {
    if let Some(missing) = missing_in(error.code, &error.details) {
        return missing;
    }
    let value = js_sys::Error::new(&error.message);
    let _ = js_sys::Reflect::set(
        value.as_ref(),
        &JsValue::from_str("code"),
        &JsValue::from_str(error.code),
    );
    if let Ok(json) = serde_json::to_string(&error.details)
        && let Ok(details) = js_sys::JSON::parse(&json)
    {
        let _ = js_sys::Reflect::set(value.as_ref(), &JsValue::from_str("details"), &details);
    }
    value.into()
}
fn materialize_error(error: super::MaterializeApiError) -> JsValue {
    if let Some(missing) = missing_in(error.code, &error.details) {
        return missing;
    }
    let value = js_sys::Error::new(&error.message);
    let _ = js_sys::Reflect::set(
        value.as_ref(),
        &JsValue::from_str("version"),
        &JsValue::from_f64(f64::from(error.version)),
    );
    let _ = js_sys::Reflect::set(
        value.as_ref(),
        &JsValue::from_str("code"),
        &JsValue::from_str(error.code),
    );
    if let Ok(json) = serde_json::to_string(&error.details)
        && let Ok(details) = js_sys::JSON::parse(&json)
    {
        let _ = js_sys::Reflect::set(value.as_ref(), &JsValue::from_str("details"), &details);
    }
    value.into()
}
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
    super::validate_document_json(input).map_err(|missing| missing_error(&missing))
}
/// Stores a resource's bytes under their SHA-256 (story E2-35), for the
/// documents that name it with an empty `dataBase64`. Refuses a mismatch with
/// `resource.hash_mismatch` and more than 50 MiB with `resource.too_large`;
/// storing a hash again succeeds.
#[wasm_bindgen(js_name=putResource)]
pub fn put_resource(sha256: &str, media_type: &str, bytes: &[u8]) -> Result<(), JsValue> {
    super::put_resource(sha256, media_type, bytes)
        .map_err(|error| engine_error(error.code(), error.message(), None))
}
/// JSON `BuildInfo`: package name and version plus the git commit the
/// WebAssembly module was compiled from.
#[wasm_bindgen(js_name=buildInfo)]
pub fn build_info() -> String {
    super::build_info_json()
}
#[wasm_bindgen(js_name=evaluateTemplate)]
pub fn evaluate_template(input: &str, fields_json: &str) -> Result<String, JsValue> {
    super::evaluate_template_json(input, fields_json).map_err(|e| JsValue::from_str(&e))
}
#[wasm_bindgen(js_name=evaluateTemplateContext)]
pub fn evaluate_template_context(
    input: &str,
    fields_json: &str,
    locale: &str,
    current_date: &str,
) -> Result<String, JsValue> {
    super::evaluate_template_context_json(input, fields_json, locale, current_date)
        .map_err(|e| JsValue::from_str(&e))
}
#[wasm_bindgen(js_name=materializeRecord)]
pub fn materialize_record(
    document_json: &str,
    record_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    super::materialize_record_json(document_json, record_json, options_json)
        .map_err(materialize_error)
}
#[wasm_bindgen(js_name=planZoneBatch)]
pub fn plan_zone_batch(document_json: &str, input_json: &str) -> Result<String, JsValue> {
    super::plan_zone_batch_json(document_json, input_json).map_err(materialize_error)
}
#[wasm_bindgen(js_name=materializeZoneBatch)]
pub fn materialize_zone_batch(
    document_json: &str,
    records_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    super::materialize_zone_batch_json(document_json, records_json, options_json)
        .map_err(materialize_error)
}
#[wasm_bindgen(js_name=renderPacked)]
pub fn render_packed(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_packed(input).map_err(call_error)
}
#[wasm_bindgen(js_name=renderPng)]
pub fn render_png(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_png(input).map_err(call_error)
}
#[wasm_bindgen(js_name=measureDocument)]
pub fn measure_document(input: &str) -> Result<String, JsValue> {
    super::measure_document_json(input).map_err(call_error)
}
#[wasm_bindgen(js_name=renderPdf)]
pub fn render_pdf(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_pdf(input).map_err(call_error)
}
#[wasm_bindgen(js_name=renderBatchPdf)]
pub fn render_batch_pdf(input: &str) -> Result<Vec<u8>, JsValue> {
    super::render_batch_pdf(input).map_err(call_error)
}
#[wasm_bindgen(js_name=planSheet)]
pub fn plan_sheet(
    plan_input_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    super::plan_sheet_json(plan_input_json, layout_json, options_json).map_err(sheet_error)
}
#[wasm_bindgen(js_name=buildSheetPdf)]
pub fn build_sheet_pdf(
    documents_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<Vec<u8>, JsValue> {
    super::build_sheet_pdf_json(documents_json, layout_json, options_json).map_err(sheet_error)
}
#[wasm_bindgen(js_name=normalizePdf)]
pub fn normalize_pdf(bytes: Vec<u8>, dpi: u16, first_page_only: bool) -> Result<String, JsValue> {
    super::normalize_pdf_json(bytes, dpi, first_page_only).map_err(|e| JsValue::from_str(&e))
}
#[wasm_bindgen(js_name=extractLaPostePdf)]
pub fn extract_laposte_pdf(code: &str, bytes: Vec<u8>, dpi: u16) -> Result<String, JsValue> {
    super::extract_laposte_pdf_json(code, bytes, dpi).map_err(|e| JsValue::from_str(&e))
}
#[wasm_bindgen(js_name=renderMonoPage, unchecked_return_type = "MonoPage")]
pub fn render_mono_page(input: &str) -> Result<JsValue, JsValue> {
    let page = super::render_mono_page(input).map_err(call_error)?;
    Ok(mono_page_value(&page))
}
