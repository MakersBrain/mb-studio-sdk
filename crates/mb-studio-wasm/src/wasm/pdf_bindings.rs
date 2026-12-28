// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `#[wasm_bindgen]` exports of the PDF module, `@makersbrain/studio-sdk/pdf`
//! (story E2-38): the PDF import and La Poste stamps, which the Studio module
//! exported until then under the same names. Each returns its rasters as
//! plain objects whose grey pixels are a `Uint8Array`, where the Studio
//! module returned JSON text with the pixels as an array of numbers; the
//! other fields are unchanged. Each throws its `StudioError` as the wire
//! error, as the Studio module's exports do (`wire.rs`). The
//! `#[wasm_bindgen]` items here are all exported functions:
//! `tests/engine_api.rs` reads them.
//!
//! `importPdf` and `importLaPoste` (story E3-05) return the same imports in
//! v6 terms, as `ImportedContent` and `ImportedStamp[]` of `pdf_types.rs`:
//! plain objects whose each resource carries its PNG as a `Uint8Array`.
//!
//! Each export runs under `guarded` (story E3-51), which answers
//! `pdf.too_large` with `details.limit` `"memory"` for a call during which an
//! allocation failed, and makes a panic throw a wire error instead of
//! trapping, so that the package's wrapper of the module (`js/pdf_host.js`)
//! can read the one trap left, the abort of an allocation that failed, as
//! memory too.
use crate::wire::{set, wire};
use crate::{ErrorCode, ErrorDetails, Limit, StudioError, alloc_watch};
use mb_studio_render::import::ImportedResource;
use wasm_bindgen::prelude::*;

/// The error of a call that needed more memory than the module has (story
/// E3-51): `pdf.too_large` with `details.limit` `"memory"`.
fn out_of_memory(text: &str) -> StudioError {
    StudioError::new(ErrorCode::PdfTooLarge, text).with_details(ErrorDetails {
        limit: Some(Limit::Memory),
        ..ErrorDetails::default()
    })
}

/// Runs an export (story E3-51). A panic throws a wire error instead of
/// trapping: `pdf.too_large` with `details.limit` `"memory"` where an
/// allocation failed before it (as hayro panics when its image scaler runs
/// out of memory) or where a collection was asked to hold more than the
/// 32-bit module can address ("capacity overflow", such as a 65,535 by 65,535
/// image), and `pdf.invalid` for any other panic. A call that returns, with a
/// result or an error, while an allocation failed during it answers
/// `pdf.too_large` with `details.limit` `"memory"` too, since what it returns
/// may lack what the allocation was for, such as an image a decoder dropped.
///
/// The panic hook, set once, throws the error out of the module through the
/// frames of the panic, which neither unwind nor return: the instance keeps
/// what they held and the stack they used. A wire error after a panic is
/// therefore the last answer an instance should give, and the package's
/// wrapper runs each call in an instance of its own. The only traps left are
/// the abort of an allocation that failed where its caller cannot go on
/// without it, and the rare fault of an engine, such as a stack overflow.
fn guarded(run: impl FnOnce() -> Result<JsValue, JsValue>) -> Result<JsValue, JsValue> {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let error = if alloc_watch::failed() {
                out_of_memory("allocation failed")
            } else if info.payload_as_str() == Some("capacity overflow") {
                out_of_memory("allocation over the address space")
            } else {
                StudioError::new(ErrorCode::PdfInvalid, "panic while reading the PDF")
            };
            wasm_bindgen::throw_val(wire(error));
        }));
    });
    alloc_watch::reset();
    let result = run();
    if alloc_watch::failed() {
        return Err(wire(out_of_memory("allocation failed")));
    }
    result
}

/// A result of an import as a plain object: its JSON, parsed. The results
/// always serialise; a fault would be `pdf.invalid`.
fn plain<T: serde::Serialize>(value: &T) -> Result<JsValue, JsValue> {
    let fault = || {
        wire(StudioError::new(
            ErrorCode::PdfInvalid,
            "result not serialisable",
        ))
    };
    let text = serde_json::to_string(value).map_err(|_| fault())?;
    js_sys::JSON::parse(&text).map_err(|_| fault())
}

/// Sets `bytes`, the PNG as a `Uint8Array`, on the plain object of an
/// `ImportedResource`, which serialises as its `resource` alone.
fn add_bytes(value: &JsValue, image: &ImportedResource) {
    if let Some(object) = value.dyn_ref::<js_sys::Object>() {
        set(
            object,
            "bytes",
            &js_sys::Uint8Array::from(image.bytes.as_slice()),
        );
    }
}

/// A grey raster as a `PdfPage` or a `LaPosteStamp` of `pdf_types.rs`: its
/// page, given twice as `page` and `sourcePage` as the JSON results gave it,
/// its slot where it is a stamp, its size in micrometres and its pixels.
fn raster_value(
    page: u32,
    slot: Option<u16>,
    width_um: i64,
    height_um: i64,
    raster: &mb_studio_render::v5::raster::GrayRaster,
) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "page", &JsValue::from_f64(f64::from(page)));
    set(&value, "sourcePage", &JsValue::from_f64(f64::from(page)));
    if let Some(slot) = slot {
        set(&value, "slot", &JsValue::from_f64(f64::from(slot)));
    }
    set(&value, "widthUm", &JsValue::from_f64(width_um as f64));
    set(&value, "heightUm", &JsValue::from_f64(height_um as f64));
    set(
        &value,
        "rasterWidth",
        &JsValue::from_f64(f64::from(raster.width)),
    );
    set(
        &value,
        "rasterHeight",
        &JsValue::from_f64(f64::from(raster.height)),
    );
    set(
        &value,
        "pixels",
        &js_sys::Uint8Array::from(raster.pixels.as_slice()),
    );
    value.into()
}

/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=normalizePdf, unchecked_return_type = "PdfPage[]")]
pub fn normalize_pdf(bytes: Vec<u8>, dpi: u16, first_page_only: bool) -> Result<JsValue, JsValue> {
    guarded(|| {
        let pages = super::normalize_pdf(bytes, dpi, first_page_only).map_err(wire)?;
        let values = js_sys::Array::new();
        for page in &pages {
            values.push(&raster_value(
                page.page,
                None,
                page.width_um,
                page.height_um,
                &page.raster,
            ));
        }
        Ok(values.into())
    })
}
/// Throws a `StudioError` when it fails: a code of
/// `fixtures/engine-errors.json` with its fixed message (story E2-36).
#[wasm_bindgen(js_name=extractLaPostePdf, unchecked_return_type = "LaPosteStamp[]")]
pub fn extract_laposte_pdf(code: &str, bytes: Vec<u8>, dpi: u16) -> Result<JsValue, JsValue> {
    guarded(|| {
        let stamps = super::extract_laposte_pdf(code, bytes, dpi).map_err(wire)?;
        let values = js_sys::Array::new();
        for stamp in &stamps {
            values.push(&raster_value(
                stamp.page,
                Some(stamp.slot),
                stamp.width_um,
                stamp.height_um,
                &stamp.raster,
            ));
        }
        Ok(values.into())
    })
}
/// `Engine.importPdf` (story E3-05): the pages `optionsJson`
/// (`PdfImportOptions`) names, or every page, each as one image element over
/// a grey PNG of the page, with the PNGs as resources with their bytes.
/// Throws a `StudioError` when it fails.
#[wasm_bindgen(js_name=importPdf, unchecked_return_type = "ImportedContent")]
pub fn import_pdf(bytes: Vec<u8>, options_json: &str) -> Result<JsValue, JsValue> {
    guarded(|| {
        let content = super::import_pdf(bytes, options_json).map_err(wire)?;
        let value = plain(&content)?;
        let resources = js_sys::Reflect::get(&value, &JsValue::from_str("resources"))?;
        let resources: js_sys::Array = resources.unchecked_into();
        for (index, image) in content.resources.iter().enumerate() {
            add_bytes(&resources.get(index as u32), image);
        }
        Ok(value)
    })
}
/// `Engine.importLaPoste` (story E3-05): the occupied stamps of the sheet
/// format of `optionsJson` (`LaPosteImportOptions`) on the pages it names,
/// or on every page, each with its image as a grey PNG with its bytes.
/// Throws a `StudioError` when it fails.
#[wasm_bindgen(js_name=importLaPoste, unchecked_return_type = "ImportedStamp[]")]
pub fn import_laposte(bytes: Vec<u8>, options_json: &str) -> Result<JsValue, JsValue> {
    guarded(|| {
        let stamps = super::import_laposte(bytes, options_json).map_err(wire)?;
        let value = plain(&stamps)?;
        let values: &js_sys::Array = value.unchecked_ref();
        for (index, stamp) in stamps.iter().enumerate() {
            let image =
                js_sys::Reflect::get(&values.get(index as u32), &JsValue::from_str("image"))?;
            add_bytes(&image, &stamp.image);
        }
        Ok(value)
    })
}
