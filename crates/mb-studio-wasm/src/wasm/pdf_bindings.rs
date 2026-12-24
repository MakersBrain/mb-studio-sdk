// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `#[wasm_bindgen]` exports of the PDF module, `@makersbrain/studio-sdk/pdf`
//! (story E2-38): the PDF import and La Poste stamps, which the Studio module
//! exported until then under the same names. Each returns its rasters as
//! plain objects whose grey pixels are a `Uint8Array`, where the Studio
//! module returned JSON text with the pixels as an array of numbers; the
//! other fields and the error texts are unchanged. `tests/engine_api.rs`
//! reads them.
use wasm_bindgen::prelude::*;

fn set(object: &js_sys::Object, name: &str, value: &JsValue) {
    let _ = js_sys::Reflect::set(object, &JsValue::from_str(name), value);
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

#[wasm_bindgen(js_name=normalizePdf, unchecked_return_type = "PdfPage[]")]
pub fn normalize_pdf(bytes: Vec<u8>, dpi: u16, first_page_only: bool) -> Result<JsValue, JsValue> {
    let pages =
        super::normalize_pdf(bytes, dpi, first_page_only).map_err(|e| JsValue::from_str(&e))?;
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
}
#[wasm_bindgen(js_name=extractLaPostePdf, unchecked_return_type = "LaPosteStamp[]")]
pub fn extract_laposte_pdf(code: &str, bytes: Vec<u8>, dpi: u16) -> Result<JsValue, JsValue> {
    let stamps = super::extract_laposte_pdf(code, bytes, dpi).map_err(|e| JsValue::from_str(&e))?;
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
}
