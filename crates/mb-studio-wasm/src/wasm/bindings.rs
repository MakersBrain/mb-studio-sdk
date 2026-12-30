// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `#[wasm_bindgen]` exports of the Studio module: each wraps a plain
//! function of `src/lib.rs` under the name the printer module exports it by
//! today, and throws its `StudioError` as the wire error (`wire`, in
//! `wire.rs`). The PDF import is the PDF module's, in `pdf_bindings.rs`
//! (story E2-38). The `#[wasm_bindgen]` items here are all exported
//! functions: `tests/engine_api.rs` reads them.
use crate::wire::{set, wire, wire_notice};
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
    set(&value, "media", &media_value(&page.media));
    value.into()
}
/// The media of a page as plain numbers in micrometres.
fn media_value(media: &super::PageMedia) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "widthUm", &JsValue::from_f64(media.width_um as f64));
    set(
        &value,
        "heightUm",
        &JsValue::from_f64(media.height_um as f64),
    );
    set(&value, "continuous", &JsValue::from_bool(media.continuous));
    value.into()
}
/// A page as `renderPage` returns it: plain numbers, the pixels as a
/// `Uint8Array` and the media in micrometres.
fn rgba_page_value(page: &super::RgbaPage) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "kind", &JsValue::from_str("rgba"));
    set(&value, "width", &JsValue::from_f64(f64::from(page.width)));
    set(&value, "height", &JsValue::from_f64(f64::from(page.height)));
    set(&value, "dpi", &JsValue::from_f64(f64::from(page.dpi)));
    set(
        &value,
        "pixels",
        &js_sys::Uint8Array::from(page.pixels.as_slice()),
    );
    set(&value, "media", &media_value(&page.media));
    value.into()
}
/// A `MeasuredText` as `measureText` returns it (decisions 19 and 23 of
/// the E4 stories): `metrics`, a string; with the editor's table,
/// `clusters`, a `Float64Array` the numbers are copied into once; and with a
/// piece in the bitmap face, `cells`, a `Uint8Array` the bytes are copied
/// into once.
fn measured_text_value(measured: &super::MeasuredText) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "metrics", &JsValue::from_str(&measured.metrics));
    if let Some(clusters) = &measured.clusters {
        set(
            &value,
            "clusters",
            &js_sys::Float64Array::from(clusters.as_slice()),
        );
    }
    if let Some(cells) = &measured.cells {
        set(&value, "cells", &js_sys::Uint8Array::from(cells.as_slice()));
    }
    value.into()
}
/// An `ExportedFile` as `exportDocument` returns it (story E4-24, decision
/// 23 of the E4 stories): `bytes`, a `Uint8Array` the file is copied into
/// once, and `notices`, the wire notices in order.
fn exported_file_value(file: &super::ExportedFile) -> JsValue {
    let value = js_sys::Object::new();
    set(
        &value,
        "bytes",
        &js_sys::Uint8Array::from(file.bytes.as_slice()),
    );
    let notices = js_sys::Array::new();
    for notice in &file.notices {
        notices.push(&wire_notice(notice));
    }
    set(&value, "notices", &notices);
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
/// `Engine.renderPage` (story E3-04): the page whose id is `page` of a v6
/// document, given as the bytes of its JSON, drawn through the output
/// profile of `optionsJson` (`RenderOptions`), as an `RgbaPage`. Throws a
/// `StudioError` when it fails.
#[wasm_bindgen(js_name=renderPage, unchecked_return_type = "RgbaPage")]
pub fn render_page(document: &[u8], page: &str, options_json: &str) -> Result<JsValue, JsValue> {
    let page = super::render_page(document, page, options_json).map_err(wire)?;
    Ok(rgba_page_value(&page))
}
/// `Engine.measure` (story E3-04): JSON `MeasureResult` of a v6 document's
/// pages through the profile of `optionsJson` (`MeasureOptions`). Throws a
/// `StudioError` when it fails.
#[wasm_bindgen]
pub fn measure(document: &[u8], options_json: &str) -> Result<String, JsValue> {
    super::measure_json(document, options_json).map_err(wire)
}
/// `Engine.materialize` (story E3-04): JSON `[{"document", "copies"}]`, a v6
/// document filled with each record of `requestJson` (`MaterializeRequest`).
/// Throws a `StudioError` when it fails.
#[wasm_bindgen]
pub fn materialize(document: &[u8], request_json: &str) -> Result<String, JsValue> {
    super::materialize_json(document, request_json).map_err(wire)
}
/// `Engine.planZoneBatch` on a v6 document (story E3-04), under this name
/// until the v5 `planZoneBatch` goes: JSON `ZoneBatchPlan` of `requestJson`
/// (`ZoneBatchRequest`). Throws a `StudioError` when it fails.
#[wasm_bindgen(js_name=planZoneBatchV6)]
pub fn plan_zone_batch_v6(document: &[u8], request_json: &str) -> Result<String, JsValue> {
    super::plan_zone_batch_v6_json(document, request_json).map_err(wire)
}
/// `Engine.materializeZoneBatch` on a v6 document (story E3-04), under this
/// name until the v5 `materializeZoneBatch` goes: JSON array of one v6
/// document per batch page of `requestJson` (`ZoneBatchMaterializeRequest`).
/// Throws a `StudioError` when it fails.
#[wasm_bindgen(js_name=materializeZoneBatchV6)]
pub fn materialize_zone_batch_v6(document: &[u8], request_json: &str) -> Result<String, JsValue> {
    super::materialize_zone_batch_v6_json(document, request_json).map_err(wire)
}
/// `fields` (story E3-04): JSON `{"placeholders", "inputs", "derived"}`, the
/// fields a v6 document's expressions read. Throws a `StudioError` when it
/// fails.
#[wasm_bindgen]
pub fn fields(document: &[u8]) -> Result<String, JsValue> {
    super::fields_json(document).map_err(wire)
}
/// `resolveRecord` (story E3-04): the JSON record of `recordJson` with a v6
/// document's derived columns computed, in the locale and on the date of
/// `optionsJson`, leniently with `"lenient": true`. Throws a `StudioError`
/// when it fails.
#[wasm_bindgen(js_name=resolveRecord)]
pub fn resolve_record(
    document: &[u8],
    record_json: &str,
    options_json: &str,
) -> Result<String, JsValue> {
    super::resolve_record_json(document, record_json, options_json).map_err(wire)
}

/// `Engine.projectForPrint` until C2 (story E3-06): JSON `[{"document",
/// "copies", "record", "page"}]`, the v5 documents of a print job for the
/// local agent and the cloud, the pages of the output profile `profile` of a
/// v6 document filled with the records of `requestJson`, every resource's
/// data written from the store, within the limits of `requestJson`, 6 MiB
/// each by default. Throws a `StudioError` when it fails, `print.too_large`
/// for a job over the limits. C2 deletes it.
#[wasm_bindgen(js_name=projectForPrint)]
pub fn project_for_print(
    document: &[u8],
    profile: &str,
    request_json: &str,
) -> Result<String, JsValue> {
    super::project_for_print_json(document, profile, request_json).map_err(wire)
}

// Story E3-05.
/// `Engine.export` (story E3-05): the file that `requestJson`
/// (`ExportRequest`) asks for of a v6 document given as the bytes of its
/// JSON: a batch PDF, the PDF of a label sheet, a PNG, or the SVG of a page
/// (story E4-29), as an `ExportedFile` (story E4-24): `bytes`, a
/// `Uint8Array` the file is copied into once, and `notices`, an array of
/// wire notices, what the file could not keep as the document asks. Throws
/// a `StudioError` when it fails, `export.unsupported` for `cut`.
#[wasm_bindgen(js_name=exportDocument, unchecked_return_type = "ExportedFile")]
pub fn export_document(document: &[u8], request_json: &str) -> Result<JsValue, JsValue> {
    let file = super::export_document(document, request_json).map_err(wire)?;
    Ok(exported_file_value(&file))
}
/// `Engine.planSheet` on a v6 imposition (story E3-05), under this name
/// until the v5 `planSheet` goes: JSON `SheetPlan` of `requestJson`
/// (`SheetPlanRequest`). Throws a `StudioError` when it fails.
#[wasm_bindgen(js_name=planSheetV6)]
pub fn plan_sheet_v6(request_json: &str) -> Result<String, JsValue> {
    super::plan_sheet_v6_json(request_json).map_err(wire)
}
/// `renderMonoPageV6` (story E3-05): the page whose id is `page` of a v6
/// document, given as the bytes of its JSON, drawn through the output
/// profile of `optionsJson` (`RenderOptions`) as `renderPage` draws it, as
/// the `MonoPage` that the printer module's `plan` takes, for
/// `Engine.planPrint`. Throws a `StudioError` when it fails.
#[wasm_bindgen(js_name=renderMonoPageV6, unchecked_return_type = "MonoPage")]
pub fn render_mono_page_v6(
    document: &[u8],
    page: &str,
    options_json: &str,
) -> Result<JsValue, JsValue> {
    let page = super::render_mono_page_v6(document, page, options_json).map_err(wire)?;
    Ok(mono_page_value(&page))
}
// Story E4-14.
/// `Engine.measureText` (story E4-14), synchronous, for the canvas on the
/// inline host: the `TextMetrics` of the text frame of `requestJson`
/// (`TextFrameRequest`), each line with its pieces, laid out with the fonts
/// of the module's store, as a `MeasuredText` (decisions 19 and 23 of the
/// E4 stories): `metrics`, the JSON of `TextMetrics`; only with `table:
/// true`, `clusters`, the editor's table's clusters as a `Float64Array`;
/// and only with a piece in the bitmap face, `cells`, the pieces' cells as
/// a `Uint8Array`. Throws a `StudioError` when it fails.
#[wasm_bindgen(js_name=measureText, unchecked_return_type = "MeasuredText")]
pub fn measure_text(request_json: &str) -> Result<JsValue, JsValue> {
    let measured = super::measure_text(request_json).map_err(wire)?;
    Ok(measured_text_value(&measured))
}
