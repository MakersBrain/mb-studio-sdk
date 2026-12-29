// SPDX-License-Identifier: AGPL-3.0-or-later
//! What both modules' bindings share (story E2-38): the wire error they throw,
//! the wire notice of an export (story E4-24) and the helper that builds
//! plain JavaScript objects. It holds no `#[wasm_bindgen]` item, so
//! `tests/engine_api.rs` reads nothing here.
use wasm_bindgen::prelude::*;

/// Sets `name` on `object`; setting a property of a plain object cannot fail.
pub(crate) fn set(object: &js_sys::Object, name: &str, value: &JsValue) {
    let _ = js_sys::Reflect::set(object, &JsValue::from_str(name), value);
}

/// The wire error of section 8.2 (story E2-36): a plain object of
/// `version` 1, the `code`, its fixed `message` and the `details` when there
/// are any, as `StudioError::wire_json` writes it. The error's text, which
/// can hold request data, stays in WebAssembly.
pub(crate) fn wire(error: crate::StudioError) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "version", &JsValue::from_f64(1.0));
    set(&value, "code", &JsValue::from_str(error.code().as_str()));
    set(&value, "message", &JsValue::from_str(error.message()));
    let details = error.details();
    if !details.is_empty() {
        let object = js_sys::Object::new();
        for (name, index) in [
            ("item", details.item),
            ("page", details.page),
            ("action", details.action),
        ] {
            if let Some(index) = index {
                set(&object, name, &JsValue::from_f64(f64::from(index)));
            }
        }
        if let Some(field) = &details.field {
            set(&object, "field", &JsValue::from_str(field));
        }
        // The dots of `render.qr_too_small` (story E3-02), which `renderPage`
        // returns since story E3-04.
        if let Some(dots) = details.dots {
            set(&object, "dots", &JsValue::from_f64(f64::from(dots)));
        }
        // The limit, size and limit of `print.too_large` (story E3-06).
        if let Some(limit) = details.limit {
            set(&object, "limit", &JsValue::from_str(limit.as_str()));
        }
        for (name, bytes) in [
            ("bytes", details.bytes),
            ("limitBytes", details.limit_bytes),
        ] {
            if let Some(bytes) = bytes {
                set(&object, name, &JsValue::from_f64(f64::from(bytes)));
            }
        }
        set(&value, "details", &object);
    }
    value.into()
}

/// The wire notice of an export (story E4-24): a plain object of `version`
/// 1, the `code`, its fixed `message` and the `details` when there are any,
/// as `Notice::wire_json` writes it, in the shape of the wire error.
#[cfg(feature = "studio")]
pub(crate) fn wire_notice(notice: &crate::Notice) -> JsValue {
    let value = js_sys::Object::new();
    set(&value, "version", &JsValue::from_f64(1.0));
    set(&value, "code", &JsValue::from_str(notice.code().as_str()));
    set(&value, "message", &JsValue::from_str(notice.message()));
    let details = notice.details();
    if !details.is_empty() {
        let object = js_sys::Object::new();
        if let Some(font) = &details.font {
            set(&object, "font", &JsValue::from_str(font));
        }
        set(&value, "details", &object);
    }
    value.into()
}
