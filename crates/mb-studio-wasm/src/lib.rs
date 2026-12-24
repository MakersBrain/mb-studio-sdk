// SPDX-License-Identifier: AGPL-3.0-or-later
//! WebAssembly-friendly JSON adapters over the v5 document code of
//! mb-studio-render: validation, templates, records, the render, the PNG and
//! PDF exports, sheets, the PDF import and La Poste stamps.
//!
//! These are the Studio functions of the printer SDK's WebAssembly module,
//! `mb-printer-wasm`, under the same names, with the same results and error
//! texts (story E2-12). `render_mono_page` gives the page a print plans
//! from; the printer module plans it. This crate depends on no crate of the
//! printer SDK.
//!
//! The module keeps a resource store by hash (story E2-35): [`put_resource`]
//! stores a resource's bytes once, and every function that reads a document
//! reads a resource whose `dataBase64` is empty from the store
//! ([`Document::resolve_resources`]), or fails with [`MissingResource`]. A
//! store-backed document gives every result, and every error text, that the
//! same document with its data gives: the input limit counts the data the
//! store stands in for, before any other check, and the document and output
//! limits count each resource's base64 length. The one exception is the
//! column of a JSON syntax error after an emptied resource, which counts the
//! shorter text the module was given.
#![forbid(unsafe_code)]
use mb_studio_render::store::{ResourceStore, StoreError};
use mb_studio_render::v5::{
    Document, export,
    limits::{ProcessingLimits, WireLimits},
    materialize, pdf_import, raster, render, template,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU16;

thread_local! {
    /// The module's resource store. A WebAssembly instance runs one thread,
    /// so it is the instance's store; natively each thread has its own.
    static STORE: RefCell<ResourceStore> = RefCell::new(ResourceStore::new());
}

/// Stores the bytes of one resource under their SHA-256, for the documents
/// that name it with an empty `dataBase64` (story E2-35). The bytes are
/// hashed once: storing a hash again hashes nothing and succeeds when the
/// bytes are the ones held.
///
/// # Errors
///
/// `resource.too_large` for more than 50 MiB; `resource.hash_mismatch` when
/// `sha256` is not the SHA-256 of `bytes`, written as 64 lower-case hex
/// digits, or names other bytes than the store holds.
pub fn put_resource(sha256: &str, media_type: &str, bytes: &[u8]) -> Result<(), StoreError> {
    STORE.with(|store| store.borrow_mut().put(sha256, media_type, bytes))
}

/// How many resources this thread has hashed: the store's puts and the hash
/// checks of document validation (test builds only).
#[cfg(feature = "hash-count")]
#[must_use]
pub fn resource_hash_count() -> u64 {
    mb_studio_render::store::hash_count()
}

/// The code of a call that names a resource the store does not hold.
pub const RESOURCE_MISSING: &str = "resource.missing";

/// A resource a document names with an empty `dataBase64` that the store does
/// not hold: the JSON pointer of that data in the call's input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingResource {
    pub field: String,
}

impl MissingResource {
    /// The fixed English message of `resource.missing`.
    pub const MESSAGE: &str = "A resource the document names is not in the engine's store.";
}

impl std::fmt::Display for MissingResource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(Self::MESSAGE)
    }
}

/// How a document function fails: with the text it has always failed with,
/// or with a resource the store does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    Text(String),
    Missing(MissingResource),
}

impl From<String> for CallError {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}

impl From<MissingResource> for CallError {
    fn from(missing: MissingResource) -> Self {
        Self::Missing(missing)
    }
}

impl std::fmt::Display for CallError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => formatter.write_str(text),
            Self::Missing(missing) => missing.fmt(formatter),
        }
    }
}

impl PartialEq<&str> for CallError {
    fn eq(&self, other: &&str) -> bool {
        matches!(self, Self::Text(text) if text == other)
    }
}

/// Reads the resources `document` takes from the store, and returns the base64
/// length they stand for. `prefix` is the JSON pointer of the document in the
/// call's input.
fn resolve(document: &mut Document, prefix: &str) -> Result<usize, MissingResource> {
    STORE.with(|store| {
        document
            .resolve_resources(&store.borrow())
            .map_err(|missing| MissingResource {
                field: missing.field(prefix),
            })
    })
}

/// `resolve` for each document of a request that is an array of them.
fn resolve_all(documents: &mut [Document]) -> Result<usize, MissingResource> {
    documents
        .iter_mut()
        .enumerate()
        .try_fold(0usize, |total, (index, document)| {
            Ok(total.saturating_add(resolve(document, &format!("/{index}"))?))
        })
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SheetApiError {
    pub code: &'static str,
    pub message: String,
    pub details: serde_json::Value,
}

impl SheetApiError {
    /// `resource.missing`, with the field of the data the store lacks.
    fn missing(missing: MissingResource) -> Self {
        Self {
            code: RESOURCE_MISSING,
            message: MissingResource::MESSAGE.into(),
            details: serde_json::json!({ "field": missing.field }),
        }
    }

    fn request(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: serde_json::json!({}),
        }
    }

    fn sheet(error: mb_studio_render::v5::sheet::SheetError) -> Self {
        let details = match &error {
            mb_studio_render::v5::sheet::SheetError::LabelSizeMismatch {
                item,
                actual_width_um,
                actual_height_um,
                expected_width_um,
                expected_height_um,
            } => serde_json::json!({
                "item": item,
                "actualWidthUm": actual_width_um,
                "actualHeightUm": actual_height_um,
                "expectedWidthUm": expected_width_um,
                "expectedHeightUm": expected_height_um,
            }),
            mb_studio_render::v5::sheet::SheetError::SlotOutsidePaper { index } => {
                serde_json::json!({ "index": index })
            }
            mb_studio_render::v5::sheet::SheetError::OverlappingSlots { left, right } => {
                serde_json::json!({ "left": left, "right": right })
            }
            mb_studio_render::v5::sheet::SheetError::InvalidFirstSlot { first_slot } => {
                serde_json::json!({ "firstSlot": first_slot })
            }
            mb_studio_render::v5::sheet::SheetError::InvalidDocument { item, .. }
            | mb_studio_render::v5::sheet::SheetError::Render { item, .. } => {
                serde_json::json!({ "item": item })
            }
            mb_studio_render::v5::sheet::SheetError::OutputTooLarge { limit } => {
                serde_json::json!({ "limit": limit })
            }
            _ => serde_json::json!({}),
        };
        Self {
            code: error.code(),
            message: error.to_string(),
            details,
        }
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterializeApiError {
    pub version: u8,
    pub code: &'static str,
    pub message: String,
    pub details: serde_json::Value,
}

impl MaterializeApiError {
    /// `resource.missing`, with the field of the data the store lacks.
    fn missing(missing: MissingResource) -> Self {
        Self {
            version: 1,
            code: RESOURCE_MISSING,
            message: MissingResource::MESSAGE.into(),
            details: serde_json::json!({ "field": missing.field }),
        }
    }

    fn request(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            version: 1,
            code,
            message: message.into(),
            details: serde_json::json!({}),
        }
    }

    fn materialize(error: materialize::MaterializeError) -> Self {
        let details = match &error {
            materialize::MaterializeError::InvalidDocument { count } => {
                serde_json::json!({ "count": count })
            }
            materialize::MaterializeError::Template { element, .. } => {
                serde_json::json!({ "element": element })
            }
            materialize::MaterializeError::DuplicateZone { index }
            | materialize::MaterializeError::UnknownZone { index } => {
                serde_json::json!({ "index": index })
            }
            _ => serde_json::json!({}),
        };
        Self {
            version: 1,
            code: error.code(),
            message: error.to_string(),
            details,
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct MaterializeOptionsWire {
    locale: String,
    current_date: String,
}

impl Default for MaterializeOptionsWire {
    fn default() -> Self {
        Self {
            locale: "en".into(),
            current_date: "1970-01-01".into(),
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ZoneBatchInputWire {
    record_count: u32,
    zone_ids: Vec<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct ZoneBatchOptionsWire {
    zone_ids: Vec<String>,
    locale: String,
    current_date: String,
}

impl Default for ZoneBatchOptionsWire {
    fn default() -> Self {
        Self {
            zone_ids: Vec::new(),
            locale: "en".into(),
            current_date: "1970-01-01".into(),
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SheetOptionsWire {
    first_slot: usize,
    dpi: u16,
}

impl TryFrom<SheetOptionsWire> for mb_studio_render::v5::sheet::SheetOptions {
    type Error = SheetApiError;

    fn try_from(value: SheetOptionsWire) -> Result<Self, Self::Error> {
        let dpi = NonZeroU16::new(value.dpi).ok_or_else(|| {
            SheetApiError::request("sheet.invalid_dpi", "sheet DPI must be positive")
        })?;
        Ok(Self {
            first_slot: value.first_slot,
            dpi,
        })
    }
}

fn enforce_wire(inputs: &[&str], limits: WireLimits) -> Result<(), SheetApiError> {
    enforce_wire_with(inputs, 0, limits)
}

/// The input limit of `enforce_wire`, counting also `stored` bytes of base64
/// that the store stands in for: the input's size had the document carried
/// that data, as it did before the store.
fn enforce_wire_with(
    inputs: &[&str],
    stored: usize,
    limits: WireLimits,
) -> Result<(), SheetApiError> {
    let total = inputs
        .iter()
        .try_fold(stored, |total, input| total.checked_add(input.len()));
    if total.is_none_or(|total| total > limits.max_input_bytes) {
        Err(SheetApiError::request(
            "request.too_large",
            "sheet request exceeds the encoded input limit",
        ))
    } else {
        Ok(())
    }
}

fn document_render_options(document: &Document) -> render::RenderOptions {
    render::options_for_document(document)
}

/// The limits of the exports: parsing, validating, rendering and exporting a
/// document.
fn processing_limits() -> ProcessingLimits {
    ProcessingLimits::default()
}

fn enforce_json_wire(inputs: &[&str]) -> Result<(), String> {
    enforce_json_wire_with(inputs, 0)
}

/// `enforce_json_wire`, counting also `stored` bytes of base64 that the store
/// stands in for (`enforce_wire_with`).
fn enforce_json_wire_with(inputs: &[&str], stored: usize) -> Result<(), String> {
    let limit = WireLimits::default().max_input_bytes;
    let total = inputs
        .iter()
        .try_fold(stored, |total, input| total.checked_add(input.len()));
    if total.is_none_or(|bytes| bytes > limit) {
        Err("request exceeds encoded input limit".into())
    } else {
        Ok(())
    }
}

fn bounded_json<T: serde::Serialize>(value: &T, max_output_bytes: usize) -> Result<String, String> {
    let encoded = serde_json::to_string(value).map_err(|error| error.to_string())?;
    if encoded.len() > max_output_bytes {
        Err("encoded output exceeds processing limit".into())
    } else {
        Ok(encoded)
    }
}

fn parse_document(input: &str, limits: &ProcessingLimits) -> Result<Document, CallError> {
    enforce_json_wire(&[input])?;
    let mut document = Document::from_json(input).map_err(|error| error.to_string())?;
    let stored = resolve(&mut document, "")?;
    enforce_json_wire_with(&[input], stored)?;
    document.validate_with_limits(limits).map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    Ok(document)
}

/// The validation errors of a document, as JSON text: `[]` when it is valid.
///
/// # Errors
///
/// Only a resource the store does not hold; every other fault is in the list.
pub fn validate_document_json(input: &str) -> Result<String, MissingResource> {
    if let Err(error) = enforce_json_wire(&[input]) {
        return Ok(serialize_validation_errors(&[error]));
    }
    let limits = processing_limits();
    Ok(match Document::from_json(input) {
        Ok(mut d) => {
            let stored = resolve(&mut d, "")?;
            if let Err(error) = enforce_json_wire_with(&[input], stored) {
                return Ok(serialize_validation_errors(&[error]));
            }
            match d.validate_with_limits(&limits) {
                Ok(()) => "[]".into(),
                Err(e) => serialize_validation_errors(
                    &e.iter().map(ToString::to_string).collect::<Vec<_>>(),
                ),
            }
        }
        Err(e) => serialize_validation_errors(&[e.to_string()]),
    })
}

fn serialize_validation_errors(errors: &[String]) -> String {
    serde_json::to_string(errors)
        .unwrap_or_else(|_| "[\"validation error serialization failed\"]".into())
}

/// Identity of this Studio SDK build, recorded at compile time by `build.rs`.
/// Unlike the printer module's, it names no protocol source commit: this
/// module plans nothing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    /// Cargo package name of the bindings crate.
    pub name: &'static str,
    /// Cargo package version shared by every workspace crate.
    pub version: &'static str,
    /// Full git commit the bindings were compiled from, or `unknown`.
    pub commit: &'static str,
    /// Whether tracked files were modified when the bindings were compiled.
    pub dirty: bool,
}
pub const BUILD_INFO: BuildInfo = BuildInfo {
    name: env!("CARGO_PKG_NAME"),
    version: env!("CARGO_PKG_VERSION"),
    commit: env!("MB_STUDIO_SDK_GIT_COMMIT"),
    dirty: matches!(env!("MB_STUDIO_SDK_GIT_DIRTY").as_bytes(), b"1"),
};
pub fn build_info_json() -> String {
    serde_json::to_string(&BUILD_INFO)
        .unwrap_or_else(|_| "{\"name\":\"mb-studio-wasm\",\"version\":\"unknown\"}".into())
}
pub fn evaluate_template_json(input: &str, fields_json: &str) -> Result<String, String> {
    enforce_json_wire(&[input, fields_json])?;
    let fields: BTreeMap<String, String> =
        serde_json::from_str(fields_json).map_err(|e| e.to_string())?;
    template::evaluate(input, &fields).map_err(|e| e.to_string())
}
pub fn evaluate_template_context_json(
    input: &str,
    fields_json: &str,
    locale: &str,
    current_date: &str,
) -> Result<String, String> {
    enforce_json_wire(&[input, fields_json, locale, current_date])?;
    let fields: BTreeMap<String, String> =
        serde_json::from_str(fields_json).map_err(|e| e.to_string())?;
    template::evaluate_with_context(
        input,
        template::Context {
            fields: &fields,
            locale,
            current_date,
        },
    )
    .map_err(|e| e.to_string())
}

pub fn materialize_record_json(
    document_json: &str,
    record_json: &str,
    options_json: &str,
) -> Result<String, MaterializeApiError> {
    enforce_materialize_wire(&[document_json, record_json, options_json])?;
    let mut document: Document = serde_json::from_str(document_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    let stored = resolve(&mut document, "").map_err(MaterializeApiError::missing)?;
    enforce_materialize_wire_with(&[document_json, record_json, options_json], stored)?;
    let record: BTreeMap<String, String> = serde_json::from_str(record_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    let options: MaterializeOptionsWire = serde_json::from_str(options_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    let output = materialize::materialize_record(
        &document,
        &record,
        materialize::MaterializeOptions {
            locale: &options.locale,
            current_date: &options.current_date,
        },
    )
    .map_err(MaterializeApiError::materialize)?;
    serde_json::to_string(&output)
        .map_err(|error| MaterializeApiError::request("request.encode_failed", error.to_string()))
}

pub fn plan_zone_batch_json(
    document_json: &str,
    input_json: &str,
) -> Result<String, MaterializeApiError> {
    enforce_materialize_wire(&[document_json, input_json])?;
    let mut document: Document = serde_json::from_str(document_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    let stored = resolve(&mut document, "").map_err(MaterializeApiError::missing)?;
    enforce_materialize_wire_with(&[document_json, input_json], stored)?;
    let input: ZoneBatchInputWire = serde_json::from_str(input_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    if input.record_count > WireLimits::default().max_request_documents {
        return Err(MaterializeApiError::request(
            "request.too_many_documents",
            "zone batch request contains too many records",
        ));
    }
    let output = materialize::plan_zone_batch(&document, input.record_count, &input.zone_ids)
        .map_err(MaterializeApiError::materialize)?;
    serde_json::to_string(&output)
        .map_err(|error| MaterializeApiError::request("request.encode_failed", error.to_string()))
}

pub fn materialize_zone_batch_json(
    document_json: &str,
    records_json: &str,
    options_json: &str,
) -> Result<String, MaterializeApiError> {
    enforce_materialize_wire(&[document_json, records_json, options_json])?;
    let mut document: Document = serde_json::from_str(document_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    let stored = resolve(&mut document, "").map_err(MaterializeApiError::missing)?;
    enforce_materialize_wire_with(&[document_json, records_json, options_json], stored)?;
    let records: Vec<BTreeMap<String, String>> = serde_json::from_str(records_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    let options: ZoneBatchOptionsWire = serde_json::from_str(options_json)
        .map_err(|error| MaterializeApiError::request("request.invalid_json", error.to_string()))?;
    if records.len() > WireLimits::default().max_request_documents as usize {
        return Err(MaterializeApiError::request(
            "request.too_many_documents",
            "materialization request contains too many records",
        ));
    }
    let output = materialize::materialize_zone_batch(
        &document,
        &records,
        &options.zone_ids,
        materialize::MaterializeOptions {
            locale: &options.locale,
            current_date: &options.current_date,
        },
    )
    .map_err(MaterializeApiError::materialize)?;
    serde_json::to_string(&output)
        .map_err(|error| MaterializeApiError::request("request.encode_failed", error.to_string()))
}

fn enforce_materialize_wire(inputs: &[&str]) -> Result<(), MaterializeApiError> {
    enforce_materialize_wire_with(inputs, 0)
}

/// `enforce_materialize_wire`, counting also `stored` bytes of base64 that the
/// store stands in for (`enforce_wire_with`).
fn enforce_materialize_wire_with(
    inputs: &[&str],
    stored: usize,
) -> Result<(), MaterializeApiError> {
    let limit = WireLimits::default().max_input_bytes;
    let total = inputs
        .iter()
        .try_fold(stored, |total, input| total.checked_add(input.len()));
    if total.is_none_or(|bytes| bytes > limit) {
        Err(MaterializeApiError::request(
            "request.too_large",
            "materialization request exceeds the encoded input limit",
        ))
    } else {
        Ok(())
    }
}
pub fn render_packed(input: &str) -> Result<Vec<u8>, CallError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let output = render::render_with_limits(&doc, document_render_options(&doc), &limits)
        .map_err(|e| e.to_string())?
        .pack_msb()
        .map_err(|e| e.to_string())?;
    if output.len() > limits.max_output_bytes {
        Err(CallError::Text(
            "packed raster exceeds processing limit".into(),
        ))
    } else {
        Ok(output)
    }
}
pub fn render_png(input: &str) -> Result<Vec<u8>, CallError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let raster = render::render_with_limits(&doc, document_render_options(&doc), &limits)
        .map_err(|e| e.to_string())?;
    Ok(export::png_with_limits(&raster, doc.media.dpi, &limits).map_err(|e| e.to_string())?)
}
pub fn measure_document_json(input: &str) -> Result<String, CallError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let measurement = render::measure_with_limits(&doc, &limits).map_err(|e| e.to_string())?;
    Ok(bounded_json(&measurement, limits.max_output_bytes)?)
}
pub fn render_pdf(input: &str) -> Result<Vec<u8>, CallError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let raster = render::render_with_limits(&doc, document_render_options(&doc), &limits)
        .map_err(|e| e.to_string())?;
    Ok(
        export::pdf_physical_with_limits(&raster, doc.media.width, doc.media.height, &limits)
            .map_err(|e| e.to_string())?,
    )
}
pub fn render_batch_pdf(input: &str) -> Result<Vec<u8>, CallError> {
    enforce_json_wire(&[input])?;
    let limits = processing_limits();
    let mut documents: Vec<Document> = serde_json::from_str(input).map_err(|e| e.to_string())?;
    // The stored base64 counts towards the input limit before anything else is checked, as the
    // data would have (story E2-35).
    let stored = resolve_all(&mut documents)?;
    enforce_json_wire_with(&[input], stored)?;
    if documents.is_empty()
        || documents.len() > usize::try_from(limits.max_pages).unwrap_or(usize::MAX)
        || documents.len()
            > usize::try_from(WireLimits::default().max_request_documents).unwrap_or(usize::MAX)
    {
        return Err("batch document count exceeds processing limit"
            .to_owned()
            .into());
    }
    let mut rasters = Vec::with_capacity(documents.len());
    let mut total_pixels = 0u64;
    for document in &documents {
        document.validate_with_limits(&limits).map_err(|errors| {
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
        let raster =
            render::render_with_limits(document, document_render_options(document), &limits)
                .map_err(|e| e.to_string())?;
        total_pixels = total_pixels
            .checked_add(u64::from(raster.width) * u64::from(raster.height))
            .ok_or_else(|| "batch pixels exceed processing limit".to_owned())?;
        if total_pixels > limits.max_total_pixels {
            return Err("batch pixels exceed processing limit".to_owned().into());
        }
        rasters.push(raster);
    }
    let pages = rasters
        .iter()
        .zip(&documents)
        .map(|(raster, document)| export::PdfPage {
            raster,
            width_um: document.media.width,
            height_um: document.media.height,
        })
        .collect::<Vec<_>>();
    Ok(export::pdf_pages_physical_with_limits(&pages, &limits).map_err(|e| e.to_string())?)
}

pub fn plan_sheet_json(
    plan_input_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<String, SheetApiError> {
    let wire_limits = WireLimits::default();
    enforce_wire(&[plan_input_json, layout_json, options_json], wire_limits)?;
    let input: mb_studio_render::v5::sheet::SheetPlanInput = serde_json::from_str(plan_input_json)
        .map_err(|error| SheetApiError::request("request.invalid_json", error.to_string()))?;
    if input.item_count > wire_limits.max_request_documents {
        return Err(SheetApiError::request(
            "request.too_many_documents",
            "sheet request contains too many items",
        ));
    }
    let definition: mb_studio_render::v5::sheet::SheetDefinition =
        serde_json::from_str(layout_json)
            .map_err(|error| SheetApiError::request("request.invalid_json", error.to_string()))?;
    let options: SheetOptionsWire = serde_json::from_str(options_json)
        .map_err(|error| SheetApiError::request("request.invalid_json", error.to_string()))?;
    let plan = mb_studio_render::v5::sheet::plan(
        input,
        &definition,
        options.try_into()?,
        &ProcessingLimits::default(),
    )
    .map_err(SheetApiError::sheet)?;
    serde_json::to_string(&plan)
        .map_err(|error| SheetApiError::request("internal.serialization", error.to_string()))
}

pub fn build_sheet_pdf_json(
    documents_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<Vec<u8>, SheetApiError> {
    let wire_limits = WireLimits::default();
    enforce_wire(&[documents_json, layout_json, options_json], wire_limits)?;
    let mut documents: Vec<Document> = serde_json::from_str(documents_json)
        .map_err(|error| SheetApiError::request("request.invalid_json", error.to_string()))?;
    // The stored base64 counts towards the input limit before anything else is checked, as the
    // data would have (story E2-35).
    let stored = resolve_all(&mut documents).map_err(SheetApiError::missing)?;
    enforce_wire_with(
        &[documents_json, layout_json, options_json],
        stored,
        wire_limits,
    )?;
    if documents.len()
        > usize::try_from(wire_limits.max_request_documents).map_err(|_| {
            SheetApiError::request("request.too_many_documents", "invalid document limit")
        })?
    {
        return Err(SheetApiError::request(
            "request.too_many_documents",
            "sheet request contains too many documents",
        ));
    }
    let definition: mb_studio_render::v5::sheet::SheetDefinition =
        serde_json::from_str(layout_json)
            .map_err(|error| SheetApiError::request("request.invalid_json", error.to_string()))?;
    let options: SheetOptionsWire = serde_json::from_str(options_json)
        .map_err(|error| SheetApiError::request("request.invalid_json", error.to_string()))?;
    mb_studio_render::v5::sheet::pdf(
        &documents,
        &definition,
        options.try_into()?,
        &ProcessingLimits::default(),
    )
    .map_err(SheetApiError::sheet)
}
pub fn normalize_pdf_json(
    bytes: Vec<u8>,
    dpi: u16,
    first_page_only: bool,
) -> Result<String, String> {
    if bytes.len() > WireLimits::default().max_input_bytes {
        return Err("PDF input exceeds encoded input limit".into());
    }
    let mut limits = processing_limits();
    let json_pixels = u64::try_from(limits.max_output_bytes / 4).unwrap_or(u64::MAX);
    limits.max_canvas_pixels = limits.max_canvas_pixels.min(json_pixels);
    limits.max_total_pixels = limits.max_total_pixels.min(json_pixels);
    let pages = pdf_import::normalize_with_limits(bytes, dpi, first_page_only, &limits)
        .map_err(|e| e.to_string())?;
    let values: Vec<_> = pages
        .into_iter()
        .map(|page| {
            serde_json::json!({
                "page":page.page,"sourcePage":page.page,"widthUm":page.width_um,"heightUm":page.height_um,
                "rasterWidth":page.raster.width,"rasterHeight":page.raster.height,
                "pixels":page.raster.pixels
            })
        })
        .collect();
    bounded_json(&values, limits.max_output_bytes)
}
pub fn extract_laposte_pdf_json(code: &str, bytes: Vec<u8>, dpi: u16) -> Result<String, String> {
    if bytes.len() > WireLimits::default().max_input_bytes {
        return Err("PDF input exceeds encoded input limit".into());
    }
    let mut limits = processing_limits();
    let json_pixels = u64::try_from(limits.max_output_bytes / 4).unwrap_or(u64::MAX);
    limits.max_canvas_pixels = limits.max_canvas_pixels.min(json_pixels);
    limits.max_total_pixels = limits.max_total_pixels.min(json_pixels);
    let pages =
        pdf_import::normalize_with_limits(bytes, dpi, false, &limits).map_err(|e| e.to_string())?;
    let stamps = mb_studio_render::v5::laposte::extract(&pages, code).map_err(|e| e.to_string())?;
    let values:Vec<_>=stamps.into_iter().map(|s|serde_json::json!({"page":s.page,"sourcePage":s.page,"slot":s.slot,"widthUm":s.width_um,"heightUm":s.height_um,"rasterWidth":s.raster.width,"rasterHeight":s.raster.height,"pixels":s.raster.pixels})).collect();
    bounded_json(&values, limits.max_output_bytes)
}

/// The media a page was rendered for, in micrometres: the document's width
/// and height, and whether it is a continuous roll, whose height is the
/// length to feed. It serialises as the printer side's `MediaSpec` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageMedia {
    pub width_um: i64,
    pub height_um: i64,
    pub continuous: bool,
}

/// A rendered page, the page a thermal print plans from: the dots packed
/// most significant bit first, each row padded to whole bytes, with the
/// document's dpi and media. It is what the printer module's `plan` takes as
/// a `MonoPage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonoPage {
    pub raster: raster::PackedMonoRaster,
    pub dpi: u16,
    pub media: PageMedia,
}

/// Renders a v5 document to the page its thermal print plans from: the
/// render dithered with the document's own setting, packed eight dots to a
/// byte, most significant bit first, with the document's dpi and media.
///
/// The printer module's `plan` plans such pages; the two together give the
/// plan of the printer module's `renderProtocolPlanWithOptions`, error texts
/// included.
///
/// # Errors
///
/// The text of the first fault: the encoded input limit, the JSON, the
/// document's validation or the render; or a resource the store lacks.
pub fn render_mono_page(input: &str) -> Result<MonoPage, CallError> {
    let limits = processing_limits();
    let document = parse_document(input, &limits)?;
    let raster = render::render_with_limits(&document, document_render_options(&document), &limits)
        .map_err(|e| e.to_string())?;
    // The render is a valid one-bit raster within the document limits, so
    // packing it cannot fail; the printer module refuses an invalid page with
    // this text, as its head fitting did.
    let raster = raster::PackedMonoRaster::from_mono(&raster, u64::MAX)
        .map_err(|_| CallError::Text("canvas is too large".to_owned()))?;
    Ok(MonoPage {
        raster,
        dpi: document.media.dpi,
        media: PageMedia {
            width_um: document.media.width,
            height_um: document.media.height,
            continuous: document.media.continuous,
        },
    })
}
#[cfg(target_arch = "wasm32")]
#[path = "wasm/bindings.rs"]
mod bindings;
#[cfg(all(target_arch = "wasm32", feature = "hash-count"))]
#[path = "wasm/hash_count.rs"]
mod hash_count;
#[cfg(target_arch = "wasm32")]
#[path = "wasm/page_types.rs"]
mod page_types;

#[cfg(test)]
mod render_option_tests {
    use super::*;

    #[test]
    fn reads_non_destructive_dither_profile_from_document_extension() {
        let input = r#"{"version":4,"name":"dither","media":{"width":1000,"height":1000,"unit":"micrometre","dpi":203,"orientation":"portrait","printableBounds":{"x":0,"y":0,"width":1000,"height":1000},"shape":"rectangle"},"coordinateSystem":{"unit":"micrometre","origin":"top-left","rounding":"half-away-from-zero"},"elements":[],"resources":[],"fields":[],"extensions":{"makersbrain.render:dither":{"algorithm":"atkinson","threshold":140}}}"#;
        let document = Document::from_json(input).unwrap();
        assert_eq!(
            document_render_options(&document).dither,
            mb_studio_render::v5::raster::Dither::Atkinson
        );
    }
}
