// SPDX-License-Identifier: AGPL-3.0-or-later
//! WebAssembly-friendly JSON adapters over the v5 document code of
//! mb-studio-render: validation, templates, records, the render, the PNG and
//! PDF exports, sheets, the PDF import and La Poste stamps.
//!
//! These are the Studio functions of the printer SDK's WebAssembly module,
//! `mb-printer-wasm`, under the same names, with the same results (story
//! E2-12). `render_mono_page` gives the page a print plans from; the printer
//! module plans it. This crate depends on no crate of the printer SDK.
//!
//! [`validate_json`] is `Engine.validate` over
//! `mb_studio_render::model::validate` (story E2-40). Story E3-04 adds the
//! other `Engine` methods on v6 documents, in `v6.rs`: [`render_page`],
//! [`measure_json`], [`materialize_json`], [`plan_zone_batch_v6_json`] and
//! [`materialize_zone_batch_v6_json`], over the projection of a v6 page onto
//! the v5 code and the v6 templates, and [`fields_json`] and
//! [`resolve_record_json`], which the inline host needs (E3-22). Story E3-06
//! adds [`project_for_print_json`], in `print.rs`, the v5 documents of a
//! print job for the local agent and the cloud, which C2 deletes.
//!
//! Every function that can fail returns a [`StudioError`] (story E2-36): a
//! code of [`ErrorCode`] with its fixed English message and bounded
//! [`ErrorDetails`], which the bindings send as the wire error of section 8.2
//! of the architecture review plan. [`StudioError::text`] keeps the text the
//! functions returned before, which never leaves WebAssembly. An export
//! returns its file with its [`Notice`]s (story E4-24), what the file could
//! not keep as the document asks, in the wire error's shape.
//!
//! The crate makes two WebAssembly modules (story E2-38): the Studio module,
//! from the default feature `studio`, and the PDF module, from the feature
//! `import-pdf` without the default, which holds the PDF import and La Poste
//! stamps (`normalize_pdf`, `extract_laposte_pdf`) and hayro, so that the
//! Studio module every session loads holds no PDF reader. Both throw the
//! same wire error. Story E3-05 adds to the PDF module `import_pdf` and
//! `import_laposte`, in `imports.rs`, which `Engine.importPdf` and
//! `Engine.importLaPoste` call: the same imports, in v6 terms.
//!
//! The Studio module keeps a resource store by hash (story E2-35): [`put_resource`]
//! stores a resource's bytes once, and every function that reads a version 5
//! document reads a resource whose `dataBase64` is empty from the store
//! ([`Document::resolve_resources`]), or fails with `resource.missing` and
//! the field of that data. A store-backed document gives every result, and
//! every error, that the same document with its data gives: the input limit
//! counts the data the store stands in for, before any other check, and the
//! document and output limits count each resource's base64 length. The one
//! exception is the column of a JSON syntax error after an emptied resource,
//! which counts the shorter text the module was given; it is in the error's
//! text only, which never leaves WebAssembly.
// No unsafe code, but for the PDF module's allocator (wasm/alloc_watch.rs,
// story E3-51), in the build of the PDF module alone.
#![cfg_attr(
    not(all(target_arch = "wasm32", feature = "import-pdf")),
    forbid(unsafe_code)
)]
#![cfg_attr(all(target_arch = "wasm32", feature = "import-pdf"), deny(unsafe_code))]
use mb_studio_render::model;
use mb_studio_render::store::{ResourceStore, StoreError, is_sha256};
use mb_studio_render::v5::{
    Document, ValidationError, export,
    limits::{ProcessingLimits, WireLimits},
    materialize, raster, render, sheet, template,
};
#[cfg(feature = "import-pdf")]
use mb_studio_render::v5::{laposte, pdf_import};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::num::NonZeroU16;

mod error;
pub use error::{ErrorCode, ErrorDetails, Limit, StudioError};
mod notice;
pub use notice::{MAX_NOTICE_FONT_CHARS, Notice, NoticeCode, NoticeDetails};
mod outputs;
mod print;
pub use print::{DEFAULT_DOCUMENT_BYTES, DEFAULT_REQUEST_BYTES, project_for_print_json};
#[cfg(feature = "import-pdf")]
mod imports;
#[cfg(feature = "import-pdf")]
pub use imports::{DEFAULT_LAPOSTE_DPI, import_laposte, import_pdf};
#[cfg(feature = "studio")]
mod text;
#[cfg(feature = "studio")]
pub use text::{
    BITMAP_CELL_BYTES, MeasuredText, TABLE_CLUSTER_STRIDE, measure_text, text_engine_faces,
};
mod v6;
pub use outputs::{
    DEFAULT_EXPORT_DPI, ExportedFile, export_document, plan_sheet_v6_json, render_mono_page_v6,
};
pub use v6::{
    RgbaPage, fields_json, layout_version, limits as v6_limits, materialize_json,
    materialize_zone_batch_v6_json, measure_json, plan_zone_batch_v6_json, render_page,
    resolve_record_json,
};

thread_local! {
    /// The module's resource store. A WebAssembly instance runs one thread,
    /// so it is the instance's store; natively each thread has its own.
    static STORE: RefCell<ResourceStore> = RefCell::new(module_store());
}

/// The ceiling of the module's store in a test build with the `small-store`
/// feature: 1 KiB, which a test reaches with small resources, where no
/// request of JSON arguments can carry the 256 MiB of
/// [`MAX_STORE_BYTES`](mb_studio_render::store::MAX_STORE_BYTES) (story
/// E2-47). The package never ships it.
#[cfg(feature = "small-store")]
pub const SMALL_STORE_BYTES: usize = 1024;

/// A new store for the module: one of 256 MiB, or of [`SMALL_STORE_BYTES`] in
/// a WebAssembly build with the `small-store` feature. Natively, where
/// `cargo test --all-features` builds every test with the feature, a thread's
/// store keeps the 256 MiB of the shipped module, and only
/// [`with_small_store`] lowers it, so the tests that put more than 1 KiB run
/// as they do without it.
#[cfg(all(feature = "small-store", target_arch = "wasm32"))]
fn module_store() -> ResourceStore {
    ResourceStore::with_ceiling(SMALL_STORE_BYTES)
}
#[cfg(not(all(feature = "small-store", target_arch = "wasm32")))]
fn module_store() -> ResourceStore {
    ResourceStore::new()
}

/// Runs `run` with this thread's store replaced by an empty one of
/// [`SMALL_STORE_BYTES`], then puts the thread's store back, also when `run`
/// panics (test builds only, natively, with the `small-store` feature): the
/// `resource.store_full` case of `fixtures/engine-errors.json` runs in it.
#[cfg(all(feature = "small-store", not(target_arch = "wasm32")))]
pub fn with_small_store<T>(run: impl FnOnce() -> T) -> T {
    /// Puts the thread's store back when dropped, as a panic unwinds too.
    struct Restore(Option<ResourceStore>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(earlier) = self.0.take() {
                STORE.with(|store| store.replace(earlier));
            }
        }
    }
    let _restore =
        Restore(Some(STORE.with(|store| {
            store.replace(ResourceStore::with_ceiling(SMALL_STORE_BYTES))
        })));
    run()
}

/// Stores the bytes of one resource under their SHA-256, for the documents
/// that name it with an empty `dataBase64` (story E2-35). The bytes are
/// hashed once: storing a hash again hashes nothing and succeeds when the
/// bytes are the ones held. The store keeps the vector it is given without
/// copying it, and drops one it does not keep (story E2-46).
///
/// The store keeps the resource until [`retain_resources`] leaves its hash
/// out, and refuses one whose bytes would take it over the 256 MiB it holds
/// at most (story E2-47).
///
/// # Errors
///
/// `resource.too_large` for more than 50 MiB; `resource.hash_mismatch` when
/// `sha256` is not the SHA-256 of `bytes`, written as 64 lower-case hex
/// digits, or names other bytes than the store holds; `resource.store_full`
/// when the store does not hold `sha256` and the bytes would take it over
/// its ceiling, checked before they are hashed.
pub fn put_resource(sha256: &str, media_type: &str, bytes: Vec<u8>) -> Result<(), StudioError> {
    STORE
        .with(|store| store.borrow_mut().put(sha256, media_type, bytes))
        .map_err(|error| {
            let code = match error {
                StoreError::HashMismatch => ErrorCode::ResourceHashMismatch,
                StoreError::TooLarge => ErrorCode::ResourceTooLarge,
                StoreError::Full => ErrorCode::ResourceStoreFull,
            };
            StudioError::new(code, error.message())
        })
}

/// Keeps in the module's store only the resources whose SHA-256 is in
/// `keep_json`, a JSON array of SHA-256s each written as 64 lower-case hex
/// digits, and drops the others (story E2-47). The editor sends the hashes
/// its open documents and running jobs use. A hash the store does not hold
/// changes nothing; a later put of a dropped hash stores it again. Calls run
/// one at a time, so no running call reads bytes it drops. The text engine
/// of `measureText` drops the faces it read from the resources dropped
/// (story E4-14), and reads a face again once its resource is put back.
///
/// # Errors
///
/// `request.invalid_json` for text that is not a JSON array of strings, or
/// a string in it that is not 64 lower-case hex digits; the store is then
/// left as it was.
pub fn retain_resources(keep_json: &str) -> Result<(), StudioError> {
    let keep: Vec<String> = serde_json::from_str(keep_json).map_err(invalid_json)?;
    if let Some(index) = keep.iter().position(|sha256| !is_sha256(sha256)) {
        return Err(StudioError::new(
            ErrorCode::RequestInvalidJson,
            format!("keep-list entry {index} is not a SHA-256 of 64 lower-case hex digits"),
        ));
    }
    let keep: HashSet<String> = keep.into_iter().collect();
    STORE.with(|store| store.borrow_mut().retain(&keep));
    #[cfg(feature = "studio")]
    text::retain_faces();
    Ok(())
}

/// How many resources this thread has hashed: the store's puts and the hash
/// checks of document validation (test builds only).
#[cfg(feature = "hash-count")]
#[must_use]
pub fn resource_hash_count() -> u64 {
    mb_studio_render::store::hash_count()
}

/// Reads the resources `document` takes from the store, and returns the base64
/// length they stand for. `prefix` is the JSON pointer of the document in the
/// call's input: a resource the store lacks is `resource.missing` with the
/// field of its empty data, such as `/1/resources/0/dataBase64`.
fn resolve(document: &mut Document, prefix: &str) -> Result<usize, StudioError> {
    STORE.with(|store| {
        document
            .resolve_resources(&store.borrow())
            .map_err(|missing| {
                let field = missing.field(prefix);
                StudioError::new(
                    ErrorCode::ResourceMissing,
                    format!("resource missing from the store: {field}"),
                )
                .with_details(ErrorDetails {
                    field: Some(field),
                    ..ErrorDetails::default()
                })
            })
    })
}

/// `resolve` for each document of a request that is an array of them.
fn resolve_all(documents: &mut [Document]) -> Result<usize, StudioError> {
    documents
        .iter_mut()
        .enumerate()
        .try_fold(0usize, |total, (index, document)| {
            Ok(total.saturating_add(resolve(document, &format!("/{index}"))?))
        })
}

/// A JSON argument that does not parse, or not as the export reads it.
fn invalid_json(error: serde_json::Error) -> StudioError {
    StudioError::new(ErrorCode::RequestInvalidJson, error.to_string())
}

/// The failed validation of a document: `document.limit_exceeded` when the
/// document is over the limits the validation checks first, which it then
/// reports alone, and `document.invalid` otherwise. The text joins the
/// faults, as the exports threw them before.
fn invalid_document(errors: &[ValidationError]) -> StudioError {
    let text = errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ");
    let code = if matches!(errors.first(), Some(ValidationError::Limit(_))) {
        ErrorCode::DocumentLimitExceeded
    } else {
        ErrorCode::DocumentInvalid
    };
    StudioError::new(code, text)
}

/// A render that fails. Its validation fault cannot happen after the
/// exports' own validation, and reads as one.
fn render_error(error: render::RenderError) -> StudioError {
    let code = match &error {
        render::RenderError::Validation(_) => ErrorCode::DocumentInvalid,
        render::RenderError::TooLarge => ErrorCode::RenderTooLarge,
        render::RenderError::Resource(_) => ErrorCode::RenderResource,
        render::RenderError::Barcode(_) => ErrorCode::RenderBarcode,
        render::RenderError::Qr => ErrorCode::RenderQr,
        render::RenderError::Font(_) => ErrorCode::RenderFont,
    };
    StudioError::new(code, error.to_string())
}

/// An export or a packing that fails after the render: the raster or the
/// output over the processing limits. The other faults (an encoder's, an
/// empty PDF, media or a resolution that is not positive) cannot happen
/// after the validation and the render, and read as that.
fn export_error(error: impl ToString) -> StudioError {
    StudioError::new(ErrorCode::RenderTooLarge, error.to_string())
}

/// The `template.*` code of a template that fails.
fn template_code(error: &template::TemplateError) -> ErrorCode {
    match error {
        template::TemplateError::Unclosed => ErrorCode::TemplateUnclosed,
        template::TemplateError::Field(_) => ErrorCode::TemplateUnknownField,
        template::TemplateError::Transform(_) => ErrorCode::TemplateUnknownTransform,
        template::TemplateError::Limit => ErrorCode::TemplateTooLarge,
        template::TemplateError::Value(_) => ErrorCode::TemplateInvalidValue,
    }
}

fn template_error(error: template::TemplateError) -> StudioError {
    StudioError::new(template_code(&error), error.to_string())
}

/// A materialization that fails, with the element whose template fails or
/// the zone selection at fault.
fn materialize_error(error: materialize::MaterializeError) -> StudioError {
    let (code, details) = match &error {
        materialize::MaterializeError::InvalidDocument { .. } => (
            ErrorCode::MaterializeInvalidDocument,
            ErrorDetails::default(),
        ),
        materialize::MaterializeError::Template { element, .. } => (
            ErrorCode::MaterializeTemplate,
            ErrorDetails::element(*element),
        ),
        materialize::MaterializeError::LimitExceeded => {
            (ErrorCode::MaterializeLimitExceeded, ErrorDetails::default())
        }
        materialize::MaterializeError::NoZones => {
            (ErrorCode::BatchNoZones, ErrorDetails::default())
        }
        materialize::MaterializeError::DuplicateZone { index } => {
            (ErrorCode::BatchDuplicateZone, ErrorDetails::item(*index))
        }
        materialize::MaterializeError::UnknownZone { index } => {
            (ErrorCode::BatchUnknownZone, ErrorDetails::item(*index))
        }
    };
    StudioError::new(code, error.to_string()).with_details(details)
}

/// A sheet plan or sheet PDF that fails, with the label at fault. A raster
/// or export fault of a planned sheet, and its PDF over the output limit,
/// cannot happen within the plan's raster limits, and read as the sheet too
/// large to render. This is the only table of the sheet errors' codes.
fn sheet_error(error: sheet::SheetError) -> StudioError {
    use sheet::SheetError;
    let (code, details) = match &error {
        SheetError::EmptyJob => (ErrorCode::SheetEmptyJob, ErrorDetails::default()),
        SheetError::EmptyLayout => (ErrorCode::SheetEmptyLayout, ErrorDetails::default()),
        SheetError::InvalidLayoutId => (ErrorCode::SheetInvalidLayoutId, ErrorDetails::default()),
        SheetError::InvalidPaper { .. } => (ErrorCode::SheetInvalidPaper, ErrorDetails::default()),
        SheetError::InvalidGrid => (ErrorCode::SheetInvalidGrid, ErrorDetails::default()),
        SheetError::SlotOutsidePaper { .. } => {
            (ErrorCode::SheetSlotOutsidePaper, ErrorDetails::default())
        }
        SheetError::OverlappingSlots { .. } => {
            (ErrorCode::SheetOverlappingSlots, ErrorDetails::default())
        }
        SheetError::InvalidFirstSlot { .. } => {
            (ErrorCode::SheetInvalidFirstSlot, ErrorDetails::default())
        }
        SheetError::LabelSizeMismatch { item, .. } => {
            (ErrorCode::SheetLabelSizeMismatch, ErrorDetails::item(*item))
        }
        SheetError::RasterTooLarge
        | SheetError::OutputTooLarge { .. }
        | SheetError::Raster(_)
        | SheetError::Export(_) => (ErrorCode::SheetRasterTooLarge, ErrorDetails::default()),
        SheetError::LimitExceeded => (ErrorCode::SheetLimitExceeded, ErrorDetails::default()),
        SheetError::GeometryOverflow => (ErrorCode::SheetGeometryOverflow, ErrorDetails::default()),
        SheetError::InvalidDocument { item, .. } => {
            (ErrorCode::SheetInvalidDocument, ErrorDetails::item(*item))
        }
        SheetError::Render { item, .. } => {
            (ErrorCode::SheetRenderFailed, ErrorDetails::item(*item))
        }
    };
    StudioError::new(code, error.to_string()).with_details(details)
}

#[cfg(feature = "import-pdf")]
fn pdf_error(error: pdf_import::PdfImportError) -> StudioError {
    let code = match &error {
        pdf_import::PdfImportError::Encrypted => ErrorCode::PdfEncrypted,
        pdf_import::PdfImportError::Invalid => ErrorCode::PdfInvalid,
        pdf_import::PdfImportError::Empty => ErrorCode::PdfEmpty,
        pdf_import::PdfImportError::TooLarge => ErrorCode::PdfTooLarge,
    };
    StudioError::new(code, error.to_string())
}

/// A La Poste extraction that fails, with the page that is not A4. A page
/// numbered from zero or an invalid raster cannot come out of the import,
/// and reads as a PDF that cannot be read.
#[cfg(feature = "import-pdf")]
fn laposte_error(error: laposte::ExtractError) -> StudioError {
    let (code, details) = match &error {
        laposte::ExtractError::Format(_) => {
            (ErrorCode::LaPosteUnknownFormat, ErrorDetails::default())
        }
        laposte::ExtractError::NotA4 { page, .. } => (
            ErrorCode::LaPosteNotA4,
            ErrorDetails::page(usize::try_from(page.saturating_sub(1)).unwrap_or(usize::MAX)),
        ),
        laposte::ExtractError::PageNumber | laposte::ExtractError::Raster => {
            (ErrorCode::PdfInvalid, ErrorDetails::default())
        }
        laposte::ExtractError::Empty => (ErrorCode::LaPosteNoStamps, ErrorDetails::default()),
    };
    StudioError::new(code, error.to_string()).with_details(details)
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

impl TryFrom<SheetOptionsWire> for sheet::SheetOptions {
    type Error = StudioError;

    fn try_from(value: SheetOptionsWire) -> Result<Self, Self::Error> {
        let dpi = NonZeroU16::new(value.dpi).ok_or_else(|| {
            StudioError::new(ErrorCode::SheetInvalidDpi, "sheet DPI must be positive")
        })?;
        Ok(Self {
            first_slot: value.first_slot,
            dpi,
        })
    }
}

/// The encoded input limit of a call, over all its JSON arguments together
/// and the `stored` bytes of base64 that the resource store stands in for:
/// `request.too_large` with `text`, the text the export threw before.
fn enforce_wire(inputs: &[&str], stored: usize, text: &str) -> Result<(), StudioError> {
    let limit = WireLimits::default().max_input_bytes;
    let total = inputs
        .iter()
        .try_fold(stored, |total, input| total.checked_add(input.len()));
    if total.is_none_or(|bytes| bytes > limit) {
        Err(StudioError::new(ErrorCode::RequestTooLarge, text))
    } else {
        Ok(())
    }
}

/// The encoded input limit of the document calls.
fn enforce_json_wire(inputs: &[&str]) -> Result<(), StudioError> {
    enforce_json_wire_with(inputs, 0)
}

/// `enforce_json_wire`, counting also `stored` bytes of stored base64.
fn enforce_json_wire_with(inputs: &[&str], stored: usize) -> Result<(), StudioError> {
    enforce_wire(inputs, stored, "request exceeds encoded input limit")
}

fn document_render_options(document: &Document) -> render::RenderOptions {
    render::options_for_document(document)
}

/// The limits of the exports: parsing, validating, rendering and exporting a
/// document.
fn processing_limits() -> ProcessingLimits {
    ProcessingLimits::default()
}

/// A result as JSON within `max_output_bytes`. A result over it, which
/// the processing limits keep the exports from reaching, is `code`; so is a
/// result that does not serialise, which the result types never fail to.
fn bounded_json<T: serde::Serialize>(
    value: &T,
    max_output_bytes: usize,
    code: ErrorCode,
) -> Result<String, StudioError> {
    let encoded =
        serde_json::to_string(value).map_err(|error| StudioError::new(code, error.to_string()))?;
    if encoded.len() > max_output_bytes {
        Err(StudioError::new(
            code,
            "encoded output exceeds processing limit",
        ))
    } else {
        Ok(encoded)
    }
}

fn parse_document(input: &str, limits: &ProcessingLimits) -> Result<Document, StudioError> {
    enforce_json_wire(&[input])?;
    let mut document = Document::from_json(input).map_err(invalid_json)?;
    let stored = resolve(&mut document, "")?;
    enforce_json_wire_with(&[input], stored)?;
    document
        .validate_with_limits(limits)
        .map_err(|errors| invalid_document(&errors))?;
    Ok(document)
}

/// The faults of a document as JSON text: an array of strings, empty for a
/// valid document. They are the result of the call, not an error, and an
/// input over the encoded input limit is one fault.
///
/// # Errors
///
/// Only `resource.missing`, for a resource the store does not hold (story
/// E2-35): every other fault is in the list.
pub fn validate_document_json(input: &str) -> Result<String, StudioError> {
    if let Err(error) = enforce_json_wire(&[input]) {
        return Ok(serialize_validation_errors(&[error.text().to_owned()]));
    }
    let limits = processing_limits();
    Ok(match Document::from_json(input) {
        Ok(mut d) => {
            let stored = resolve(&mut d, "")?;
            if let Err(error) = enforce_json_wire_with(&[input], stored) {
                return Ok(serialize_validation_errors(&[error.text().to_owned()]));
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

/// The options `validate` takes, as JSON: `ValidateOptions` of mb-studio's
/// engine contract, `{ "container": "flat" }` or `{ "container": "package" }`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ValidateOptionsWire {
    container: ContainerWire,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum ContainerWire {
    Flat,
    Package,
}

/// The longest `details.field` of a wire error, as mb-studio's
/// `isEngineError` takes it.
const MAX_FIELD_BYTES: usize = 256;

/// One refusal of `model::validate` as the wire error of section 8.2: its
/// code, its fixed message, the page index and the field, a JSON pointer of
/// schema names and indices. A field over 256 bytes is cut to its longest
/// whole-segment prefix that fits, the value that holds the fault; the
/// document's root, the empty pointer, has no field.
#[derive(Debug, serde::Serialize)]
struct ModelWireError {
    version: u8,
    code: &'static str,
    message: &'static str,
    #[serde(skip_serializing_if = "ErrorDetails::is_empty")]
    details: ErrorDetails,
}

fn model_wire_error(error: &model::ModelError) -> ModelWireError {
    let field = error.details.field.as_deref().and_then(|field| {
        let mut end = field.len();
        while end > MAX_FIELD_BYTES {
            end = field[..end].rfind('/').unwrap_or(0);
        }
        (end > 0).then(|| field[..end].to_owned())
    });
    ModelWireError {
        version: 1,
        code: error.code.as_str(),
        message: error.message,
        details: ErrorDetails {
            page: error.details.page.and_then(|page| u32::try_from(page).ok()),
            field,
            ..ErrorDetails::default()
        },
    }
}

/// What `validate` returns: `valid` first, then the document or the errors.
#[derive(serde::Serialize)]
#[serde(untagged)]
enum ValidationResult<'a> {
    Accepted {
        valid: bool,
        document: &'a model::StudioDocument,
    },
    Refused {
        valid: bool,
        errors: Vec<ModelWireError>,
    },
}

/// `Engine.validate` (story E2-40): `model::validate` of a v6 document's
/// bytes, a flat `.mbs.json` file or a package's `document.json` as
/// `options_json` says, within `DocumentLimits::default()`. The result is
/// JSON: `{ "valid": true, "document": ... }`, the document as the model
/// types write it, with the schema's defaults filled in, or
/// `{ "valid": false, "errors": [...] }`, at most 100 wire errors whose codes
/// are `model::ErrorCode`'s (`document.reference`, `document.schema`, ...).
/// A refused document is a result, not an error, an input over the 16 MiB of
/// a document included (`document.too_large`). The call fails only for its
/// options: `request.too_large` over the encoded input limit,
/// `request.invalid_json` for options that do not parse, name another
/// container or have another key.
pub fn validate_json(json: &[u8], options_json: &str) -> Result<String, StudioError> {
    enforce_json_wire(&[options_json])?;
    let options: ValidateOptionsWire = serde_json::from_str(options_json).map_err(invalid_json)?;
    let container = match options.container {
        ContainerWire::Flat => model::Container::Flat,
        ContainerWire::Package => model::Container::Package,
    };
    let errors = match model::validate(json, container, &model::DocumentLimits::default()) {
        Ok(document) => {
            let accepted = ValidationResult::Accepted {
                valid: true,
                document: &document,
            };
            // The model types always serialise; if they did not, the
            // generated types would not match the schema, which
            // `document.model` stands for.
            if let Ok(result) = serde_json::to_string(&accepted) {
                return Ok(result);
            }
            vec![ModelWireError {
                version: 1,
                code: model::ErrorCode::Model.as_str(),
                message: "The document matches the schema but not the model types.",
                details: ErrorDetails::default(),
            }]
        }
        Err(errors) => errors.iter().map(model_wire_error).collect(),
    };
    let refused = ValidationResult::Refused {
        valid: false,
        errors,
    };
    // A list of codes, fixed texts, indices and pointers always serialises.
    Ok(serde_json::to_string(&refused).unwrap_or_default())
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
pub fn evaluate_template_json(input: &str, fields_json: &str) -> Result<String, StudioError> {
    enforce_json_wire(&[input, fields_json])?;
    let fields: BTreeMap<String, String> =
        serde_json::from_str(fields_json).map_err(invalid_json)?;
    template::evaluate(input, &fields).map_err(template_error)
}
pub fn evaluate_template_context_json(
    input: &str,
    fields_json: &str,
    locale: &str,
    current_date: &str,
) -> Result<String, StudioError> {
    enforce_json_wire(&[input, fields_json, locale, current_date])?;
    let fields: BTreeMap<String, String> =
        serde_json::from_str(fields_json).map_err(invalid_json)?;
    template::evaluate_with_context(
        input,
        template::Context {
            fields: &fields,
            locale,
            current_date,
        },
    )
    .map_err(template_error)
}

/// The encoded input limit of the materialization calls, counting also
/// `stored` bytes of stored base64.
fn enforce_materialize_wire(inputs: &[&str], stored: usize) -> Result<(), StudioError> {
    enforce_wire(
        inputs,
        stored,
        "materialization request exceeds the encoded input limit",
    )
}

/// A materialized document or batch as JSON. Serialising it cannot fail; it
/// would read as the output over the limits, as the materialization's own
/// size check reads it.
fn materialized_json<T: serde::Serialize>(value: &T) -> Result<String, StudioError> {
    serde_json::to_string(value)
        .map_err(|error| StudioError::new(ErrorCode::MaterializeLimitExceeded, error.to_string()))
}

/// The context `evaluate` takes, as JSON: `EvaluationContext` of mb-studio's
/// engine contract without `now`, which the page maps to `currentDate`
/// (story E2-39). `locale` and `currentDate` default as in
/// `template::evaluate`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct EvaluationContextWire {
    record: BTreeMap<String, String>,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
}

fn default_locale() -> String {
    "en".into()
}

fn default_current_date() -> String {
    "1970-01-01".into()
}

/// `Engine.evaluate` (story E2-39): `template::evaluate_with_context`, as
/// `evaluate_template_context_json` calls it, with the record, the locale and
/// the date in one JSON context, `{ "record": { ... }, "locale": "fr",
/// "currentDate": "2026-12-24" }`. The results and errors are those of
/// `evaluate_template_context_json`; a context that does not parse, or has
/// another key, is `request.invalid_json`.
pub fn evaluate_json(source: &str, context_json: &str) -> Result<String, StudioError> {
    enforce_json_wire(&[source, context_json])?;
    let context: EvaluationContextWire =
        serde_json::from_str(context_json).map_err(invalid_json)?;
    template::evaluate_with_context(
        source,
        template::Context {
            fields: &context.record,
            locale: &context.locale,
            current_date: &context.current_date,
        },
    )
    .map_err(template_error)
}

pub fn materialize_record_json(
    document_json: &str,
    record_json: &str,
    options_json: &str,
) -> Result<String, StudioError> {
    enforce_materialize_wire(&[document_json, record_json, options_json], 0)?;
    let mut document: Document = serde_json::from_str(document_json).map_err(invalid_json)?;
    let stored = resolve(&mut document, "")?;
    enforce_materialize_wire(&[document_json, record_json, options_json], stored)?;
    let record: BTreeMap<String, String> =
        serde_json::from_str(record_json).map_err(invalid_json)?;
    let options: MaterializeOptionsWire =
        serde_json::from_str(options_json).map_err(invalid_json)?;
    let output = materialize::materialize_record(
        &document,
        &record,
        materialize::MaterializeOptions {
            locale: &options.locale,
            current_date: &options.current_date,
        },
    )
    .map_err(materialize_error)?;
    materialized_json(&output)
}

pub fn plan_zone_batch_json(document_json: &str, input_json: &str) -> Result<String, StudioError> {
    enforce_materialize_wire(&[document_json, input_json], 0)?;
    let mut document: Document = serde_json::from_str(document_json).map_err(invalid_json)?;
    let stored = resolve(&mut document, "")?;
    enforce_materialize_wire(&[document_json, input_json], stored)?;
    let input: ZoneBatchInputWire = serde_json::from_str(input_json).map_err(invalid_json)?;
    if input.record_count > WireLimits::default().max_request_documents {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "zone batch request contains too many records",
        ));
    }
    let output = materialize::plan_zone_batch(&document, input.record_count, &input.zone_ids)
        .map_err(materialize_error)?;
    materialized_json(&output)
}

pub fn materialize_zone_batch_json(
    document_json: &str,
    records_json: &str,
    options_json: &str,
) -> Result<String, StudioError> {
    enforce_materialize_wire(&[document_json, records_json, options_json], 0)?;
    let mut document: Document = serde_json::from_str(document_json).map_err(invalid_json)?;
    let stored = resolve(&mut document, "")?;
    enforce_materialize_wire(&[document_json, records_json, options_json], stored)?;
    let records: Vec<BTreeMap<String, String>> =
        serde_json::from_str(records_json).map_err(invalid_json)?;
    let options: ZoneBatchOptionsWire = serde_json::from_str(options_json).map_err(invalid_json)?;
    if records.len() > WireLimits::default().max_request_documents as usize {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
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
    .map_err(materialize_error)?;
    materialized_json(&output)
}
pub fn render_packed(input: &str) -> Result<Vec<u8>, StudioError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let output = render::render_with_limits(&doc, document_render_options(&doc), &limits)
        .map_err(render_error)?
        .pack_msb()
        .map_err(export_error)?;
    if output.len() > limits.max_output_bytes {
        Err(export_error("packed raster exceeds processing limit"))
    } else {
        Ok(output)
    }
}
pub fn render_png(input: &str) -> Result<Vec<u8>, StudioError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let raster = render::render_with_limits(&doc, document_render_options(&doc), &limits)
        .map_err(render_error)?;
    export::png_with_limits(&raster, doc.media.dpi, &limits).map_err(export_error)
}
pub fn measure_document_json(input: &str) -> Result<String, StudioError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let measurement = render::measure_with_limits(&doc, &limits).map_err(render_error)?;
    bounded_json(
        &measurement,
        limits.max_output_bytes,
        ErrorCode::RenderTooLarge,
    )
}
pub fn render_pdf(input: &str) -> Result<Vec<u8>, StudioError> {
    let limits = processing_limits();
    let doc = parse_document(input, &limits)?;
    let raster = render::render_with_limits(&doc, document_render_options(&doc), &limits)
        .map_err(render_error)?;
    export::pdf_physical_with_limits(&raster, doc.media.width, doc.media.height, &limits)
        .map_err(export_error)
}
pub fn render_batch_pdf(input: &str) -> Result<Vec<u8>, StudioError> {
    enforce_json_wire(&[input])?;
    let limits = processing_limits();
    let mut documents: Vec<Document> = serde_json::from_str(input).map_err(invalid_json)?;
    // The stored base64 counts towards the input limit before anything else is
    // checked, as the data would have (story E2-35).
    let stored = resolve_all(&mut documents)?;
    enforce_json_wire_with(&[input], stored)?;
    if documents.is_empty() {
        return Err(StudioError::new(
            ErrorCode::RequestEmptyBatch,
            "batch PDF request contains no document",
        ));
    }
    if documents.len() > usize::try_from(limits.max_pages).unwrap_or(usize::MAX)
        || documents.len()
            > usize::try_from(WireLimits::default().max_request_documents).unwrap_or(usize::MAX)
    {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "batch document count exceeds processing limit",
        ));
    }
    batch_pdf(&documents.iter().collect::<Vec<_>>(), &limits)
}

/// The PDF of `documents`, one page each in their order, as `renderBatchPdf`
/// writes it: each document validated within `limits` and rendered, at most
/// `max_total_pixels` in all (`render.too_large`), then every raster written
/// at its document's physical size. The v6 export (story E3-05) writes its
/// batch PDFs with it.
pub(crate) fn batch_pdf(
    documents: &[&Document],
    limits: &ProcessingLimits,
) -> Result<Vec<u8>, StudioError> {
    let mut rasters = Vec::with_capacity(documents.len());
    let mut total_pixels = 0u64;
    for document in documents {
        document
            .validate_with_limits(limits)
            .map_err(|errors| invalid_document(&errors))?;
        let raster =
            render::render_with_limits(document, document_render_options(document), limits)
                .map_err(render_error)?;
        total_pixels = total_pixels
            .checked_add(u64::from(raster.width) * u64::from(raster.height))
            .ok_or_else(|| export_error("batch pixels exceed processing limit"))?;
        if total_pixels > limits.max_total_pixels {
            return Err(export_error("batch pixels exceed processing limit"));
        }
        rasters.push(raster);
    }
    let pages = rasters
        .iter()
        .zip(documents)
        .map(|(raster, document)| export::PdfPage {
            raster,
            width_um: document.media.width,
            height_um: document.media.height,
        })
        .collect::<Vec<_>>();
    export::pdf_pages_physical_with_limits(&pages, limits).map_err(export_error)
}

/// The encoded input limit of the sheet calls, counting also `stored` bytes
/// of stored base64.
fn enforce_sheet_wire(inputs: &[&str], stored: usize) -> Result<(), StudioError> {
    enforce_wire(
        inputs,
        stored,
        "sheet request exceeds the encoded input limit",
    )
}

pub fn plan_sheet_json(
    plan_input_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<String, StudioError> {
    let wire_limits = WireLimits::default();
    enforce_sheet_wire(&[plan_input_json, layout_json, options_json], 0)?;
    let input: sheet::SheetPlanInput =
        serde_json::from_str(plan_input_json).map_err(invalid_json)?;
    if input.item_count > wire_limits.max_request_documents {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "sheet request contains too many items",
        ));
    }
    let definition: sheet::SheetDefinition =
        serde_json::from_str(layout_json).map_err(invalid_json)?;
    let options: SheetOptionsWire = serde_json::from_str(options_json).map_err(invalid_json)?;
    let plan = sheet::plan(
        input,
        &definition,
        options.try_into()?,
        &ProcessingLimits::default(),
    )
    .map_err(sheet_error)?;
    // A plan always serialises; it would read as a sheet over the limits.
    serde_json::to_string(&plan)
        .map_err(|error| StudioError::new(ErrorCode::SheetLimitExceeded, error.to_string()))
}

pub fn build_sheet_pdf_json(
    documents_json: &str,
    layout_json: &str,
    options_json: &str,
) -> Result<Vec<u8>, StudioError> {
    let wire_limits = WireLimits::default();
    enforce_sheet_wire(&[documents_json, layout_json, options_json], 0)?;
    let mut documents: Vec<Document> =
        serde_json::from_str(documents_json).map_err(invalid_json)?;
    // The stored base64 counts towards the input limit before anything else is
    // checked, as the data would have (story E2-35).
    let stored = resolve_all(&mut documents)?;
    enforce_sheet_wire(&[documents_json, layout_json, options_json], stored)?;
    if documents.len() > usize::try_from(wire_limits.max_request_documents).unwrap_or(usize::MAX) {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "sheet request contains too many documents",
        ));
    }
    let definition: sheet::SheetDefinition =
        serde_json::from_str(layout_json).map_err(invalid_json)?;
    let options: SheetOptionsWire = serde_json::from_str(options_json).map_err(invalid_json)?;
    sheet::pdf(
        &documents,
        &definition,
        options.try_into()?,
        &ProcessingLimits::default(),
    )
    .map_err(sheet_error)
}

/// The limits of a PDF import: the processing limits, with the pixels of one
/// page and of all pages capped at a quarter of the output limit, as when the
/// pixels crossed as JSON numbers of up to four bytes each. The pixels cross
/// as bytes now (story E2-38), and the cap stays, so that a PDF with more
/// pixels than before is still refused and the module holds no more pixels
/// than it did. The JSON result's own limit is gone, so a PDF whose result
/// came near the output limit as JSON now imports.
///
/// # Errors
///
/// `request.too_large` for a PDF over the encoded input limit.
#[cfg(feature = "import-pdf")]
fn pdf_limits(bytes: &[u8]) -> Result<ProcessingLimits, StudioError> {
    if bytes.len() > WireLimits::default().max_input_bytes {
        return Err(StudioError::new(
            ErrorCode::RequestTooLarge,
            "PDF input exceeds encoded input limit",
        ));
    }
    let mut limits = processing_limits();
    let pixels = u64::try_from(limits.max_output_bytes / 4).unwrap_or(u64::MAX);
    limits.max_canvas_pixels = limits.max_canvas_pixels.min(pixels);
    limits.max_total_pixels = limits.max_total_pixels.min(pixels);
    Ok(limits)
}

/// Renders the pages of a PDF, or its first page only, to grey rasters at
/// `dpi`: one byte a pixel, 0 for black, 255 for white, row by row. A page is
/// numbered from 1.
///
/// # Errors
///
/// The first fault: `request.too_large` over the encoded input limit, or the
/// PDF import's (`pdf.invalid`, `pdf.encrypted`, `pdf.empty`, or
/// `pdf.too_large` for a PDF over the limits).
#[cfg(feature = "import-pdf")]
pub fn normalize_pdf(
    bytes: Vec<u8>,
    dpi: u16,
    first_page_only: bool,
) -> Result<Vec<laposte::NormalizedPage>, StudioError> {
    let limits = pdf_limits(&bytes)?;
    pdf_import::normalize_with_limits(bytes, dpi, first_page_only, &limits).map_err(pdf_error)
}

/// Cuts the stamps of a La Poste sheet of format `code` out of every page of
/// a PDF rendered at `dpi`, as grey rasters as `normalize_pdf` gives them. A
/// stamp names its page and its slot, each numbered from 1.
///
/// # Errors
///
/// The first fault: those of `normalize_pdf`, or the extraction's
/// (`laposte.unknown_format`, `laposte.not_a4` with the page,
/// `laposte.no_stamps`).
#[cfg(feature = "import-pdf")]
pub fn extract_laposte_pdf(
    code: &str,
    bytes: Vec<u8>,
    dpi: u16,
) -> Result<Vec<laposte::Stamp>, StudioError> {
    let limits = pdf_limits(&bytes)?;
    let pages = pdf_import::normalize_with_limits(bytes, dpi, false, &limits).map_err(pdf_error)?;
    laposte::extract(&pages, code).map_err(laposte_error)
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
/// plan of the printer module's `renderProtocolPlanWithOptions`, and its
/// error texts where the plan fails. A document that does not render fails
/// here instead, with a [`StudioError`] whose code is the one that
/// function's text stands for (story E2-36).
///
/// # Errors
///
/// The first fault: the encoded input limit, the JSON, the document's
/// validation or the render.
pub fn render_mono_page(input: &str) -> Result<MonoPage, StudioError> {
    let limits = processing_limits();
    let document = parse_document(input, &limits)?;
    mono_page(&document, &limits)
}

/// The page of a validated v5 document as [`render_mono_page`] renders it,
/// within `limits`; `renderMonoPageV6` (story E3-05) renders a projected v6
/// page with it.
pub(crate) fn mono_page(
    document: &Document,
    limits: &ProcessingLimits,
) -> Result<MonoPage, StudioError> {
    let raster = render::render_with_limits(document, document_render_options(document), limits)
        .map_err(render_error)?;
    // The render is a valid one-bit raster within the document limits, so
    // packing it cannot fail; the printer module refuses an invalid page with
    // this text, as its head fitting did.
    let raster = raster::PackedMonoRaster::from_mono(&raster, u64::MAX)
        .map_err(|_| export_error("canvas is too large"))?;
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
#[cfg(all(target_arch = "wasm32", feature = "import-pdf"))]
#[path = "wasm/alloc_watch.rs"]
mod alloc_watch;
#[cfg(all(target_arch = "wasm32", feature = "studio"))]
#[path = "wasm/bindings.rs"]
mod bindings;
#[cfg(target_arch = "wasm32")]
#[path = "wasm/error_types.rs"]
mod error_types;
#[cfg(all(target_arch = "wasm32", feature = "studio"))]
#[path = "wasm/export_types.rs"]
mod export_types;
#[cfg(all(target_arch = "wasm32", feature = "studio", feature = "hash-count"))]
#[path = "wasm/hash_count.rs"]
mod hash_count;
#[cfg(all(target_arch = "wasm32", feature = "studio"))]
#[path = "wasm/page_types.rs"]
mod page_types;
#[cfg(all(target_arch = "wasm32", feature = "import-pdf"))]
#[path = "wasm/pdf_bindings.rs"]
mod pdf_bindings;
#[cfg(all(target_arch = "wasm32", feature = "import-pdf"))]
#[path = "wasm/pdf_types.rs"]
mod pdf_types;
#[cfg(all(target_arch = "wasm32", feature = "studio"))]
#[path = "wasm/text_types.rs"]
mod text_types;
#[cfg(all(
    target_arch = "wasm32",
    any(feature = "studio", feature = "import-pdf")
))]
#[path = "wasm/wire.rs"]
mod wire;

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

#[cfg(test)]
mod validate_tests {
    use super::*;

    fn refusal(field: Option<&str>, page: Option<usize>) -> model::ModelError {
        let mut error = model::validate(b"{}", model::Container::Flat, &Default::default())
            .unwrap_err()
            .remove(0);
        error.details.field = field.map(str::to_owned);
        error.details.page = page;
        error
    }

    /// A refusal's field fits the 256 bytes of `isEngineError`, cut at a
    /// segment; the root has no field, and no details without a page.
    #[test]
    fn the_wire_error_of_a_refusal_bounds_its_field() {
        let segment = "/elements/1234567890";
        let long = format!("/pages/0{}", segment.repeat(20));
        let to_wire = |error| serde_json::to_value(model_wire_error(&error)).unwrap();
        let wire = to_wire(refusal(Some(&long), Some(0)));
        let field = wire["details"]["field"].as_str().unwrap();
        assert!(field.len() <= MAX_FIELD_BYTES && long.starts_with(&format!("{field}/")));
        assert_eq!(wire["details"]["page"], 0);
        let wire = to_wire(refusal(Some(""), None));
        assert!(wire.get("details").is_none(), "{wire}");
        let wire = to_wire(refusal(Some("/title"), None));
        assert_eq!(wire["details"], serde_json::json!({ "field": "/title" }));
        assert_eq!(wire["version"], 1);
        assert_eq!(wire["code"], "document.schema");
    }
}
