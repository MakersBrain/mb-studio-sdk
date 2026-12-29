// SPDX-License-Identifier: AGPL-3.0-or-later
//! The errors of the exports: the safe wire error of section 8.2 of the
//! architecture review plan (story E2-36).
//!
//! Every export that can fail rejects with a plain object of `version` 1, a
//! dotted lower-case `code`, the code's fixed English `message` and, where it
//! helps, `details` of indices and a JSON pointer of property names and
//! array indices: never a value from the request, such as a document's name,
//! an element's text or id, a field name, a record value or a sheet format.
//! `fixtures/engine-errors.json` holds every code with its message and a
//! request that triggers it; `tests/engine_errors.rs` runs it natively and
//! `wasm-node-equivalence.cjs` in Node.
//!
//! Each error also keeps the text the exports threw before story E2-36
//! ([`StudioError::text`]). That text can hold request data, so it never
//! crosses the WebAssembly boundary.
use mb_studio_render::project::{ProjectError, ProjectErrorCode};
use serde::Serialize;
use std::fmt;

/// Every code the exports reject with. [`ErrorCode::ALL`] lists them in the
/// order of `fixtures/engine-errors.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorCode {
    /// `request.too_large`: the arguments of a call over the encoded input
    /// limit, or PDF bytes over it.
    RequestTooLarge,
    /// `request.invalid_json`: a JSON argument that does not parse, or not
    /// as the export reads it: a document, a record, options or a layout.
    RequestInvalidJson,
    /// `request.empty_batch`: a batch PDF of no document.
    RequestEmptyBatch,
    /// `request.too_many_documents`: more batch PDF documents, records or
    /// sheet labels than one call takes.
    RequestTooManyDocuments,
    /// `document.invalid`: a document that fails the v5 validation.
    DocumentInvalid,
    /// `document.limit_exceeded`: a document over the element, resource or
    /// resource byte limits of the validation.
    DocumentLimitExceeded,
    /// `render.too_large`: a render, a raster or an export over the
    /// processing limits.
    RenderTooLarge,
    /// `render.resource`: an image resource that cannot be decoded or drawn.
    RenderResource,
    /// `render.barcode`: barcode data its symbology cannot encode.
    RenderBarcode,
    /// `render.qr`: QR code data that is not valid or too long.
    RenderQr,
    /// `render.qr_too_small`: a QR code fitted to its box in fewer printer
    /// dots than it has modules (story E3-02); `details` gives the dots it
    /// needs.
    RenderQrTooSmall,
    /// `render.font`: an embedded font that cannot be read.
    RenderFont,
    /// `template.unclosed`: an expression without its closing `}}`.
    TemplateUnclosed,
    /// `template.unknown_field`: an expression that names a field the
    /// record lacks.
    TemplateUnknownField,
    /// `template.unknown_transform`: an expression with a transform the
    /// evaluator does not know.
    TemplateUnknownTransform,
    /// `template.too_large`: a template or its result over 1,000,000 bytes.
    TemplateTooLarge,
    /// `template.invalid_value`: a value a numeric or date transform cannot
    /// read.
    TemplateInvalidValue,
    /// `materialize.invalid_document`: a template document that fails the
    /// validation.
    MaterializeInvalidDocument,
    /// `materialize.template`: an element whose template fails; its
    /// `details.field` is the element's pointer.
    MaterializeTemplate,
    /// `materialize.limit_exceeded`: a materialization over the processing
    /// limits.
    MaterializeLimitExceeded,
    /// `batch.no_zones`: a zone batch without a zone.
    BatchNoZones,
    /// `batch.duplicate_zone`: a zone selected twice; `details.item` is the
    /// selection's index.
    BatchDuplicateZone,
    /// `batch.unknown_zone`: a zone the document does not have;
    /// `details.item` is the selection's index.
    BatchUnknownZone,
    /// `sheet.invalid_dpi`: sheet options with a resolution of zero.
    SheetInvalidDpi,
    /// `sheet.empty_job`: a sheet of no label.
    SheetEmptyJob,
    /// `sheet.empty_layout`: a sheet layout without a slot.
    SheetEmptyLayout,
    /// `sheet.invalid_layout_id`: a sheet layout whose id is empty or too
    /// long.
    SheetInvalidLayoutId,
    /// `sheet.invalid_paper`: a sheet paper size that is not positive.
    SheetInvalidPaper,
    /// `sheet.invalid_grid`: a grid layout without rows or columns.
    SheetInvalidGrid,
    /// `sheet.slot_outside_paper`: a slot outside the paper.
    SheetSlotOutsidePaper,
    /// `sheet.overlapping_slots`: two slots that overlap.
    SheetOverlappingSlots,
    /// `sheet.invalid_first_slot`: a first slot outside the layout.
    SheetInvalidFirstSlot,
    /// `sheet.label_size_mismatch`: a label whose size is not the slot's;
    /// `details.item` is the label's index.
    SheetLabelSizeMismatch,
    /// `sheet.raster_too_large`: a sheet whose pages are over the raster
    /// limits, or whose PDF would be over the output limit.
    SheetRasterTooLarge,
    /// `sheet.limit_exceeded`: a sheet over the slot, item or page limits.
    SheetLimitExceeded,
    /// `sheet.geometry_overflow`: sheet geometry that overflows.
    SheetGeometryOverflow,
    /// `sheet.invalid_document`: a label that fails the validation;
    /// `details.item` is its index.
    SheetInvalidDocument,
    /// `sheet.render_failed`: a label that does not render; `details.item`
    /// is its index.
    SheetRenderFailed,
    /// `pdf.too_large`: a PDF over the import limits. The PDF module and the
    /// package's JavaScript wrapper of it also throw it for an import that
    /// ran out of the module's memory, with `details.limit` `"memory"`, and
    /// the wrapper for one that ran out of its time, with `"time"` (story
    /// E3-51).
    PdfTooLarge,
    /// `pdf.encrypted`: an encrypted or password-protected PDF.
    PdfEncrypted,
    /// `pdf.invalid`: a PDF that cannot be read.
    PdfInvalid,
    /// `pdf.empty`: a PDF without a page.
    PdfEmpty,
    /// `laposte.unknown_format`: a La Poste sheet format the module does not
    /// know.
    LaPosteUnknownFormat,
    /// `laposte.not_a4`: a La Poste PDF page that is not A4; `details.page`
    /// is the page's index.
    LaPosteNotA4,
    /// `laposte.no_stamps`: a La Poste PDF without a stamp.
    LaPosteNoStamps,
    /// `resource.missing`: a resource a version 5 document names with an
    /// empty `dataBase64` that the store does not hold; `details.field` is
    /// the pointer of that data in the request (story E2-35). For
    /// `measureText`, a font whose bytes the store does not hold, at
    /// `/fonts/<i>/source/resource` (story E4-14).
    ResourceMissing,
    /// `resource.hash_mismatch`: `putResource` bytes whose SHA-256 is not
    /// the one given.
    ResourceHashMismatch,
    /// `resource.too_large`: `putResource` bytes over the 50 MiB of a
    /// resource.
    ResourceTooLarge,
    /// `resource.store_full`: `putResource` bytes that would take the store
    /// over the bytes it holds at most, 256 MiB (story E2-47).
    ResourceStoreFull,
    /// `print.too_large`: a print job whose v5 documents are over a limit of
    /// the service that would print them; `details.limit` names the limit,
    /// `"request"` or `"document"`, `details.bytes` the size and
    /// `details.limitBytes` the limit (story E3-06). Deleted by C2, with
    /// `projectForPrint`.
    PrintTooLarge,
    // Story E3-05.
    /// `export.unsupported`: an export to a format the module does not
    /// write yet (story E3-05): `cut`, until E6b, and `svg` in a build
    /// without the Studio module's text layout; the Studio module writes
    /// `svg` from story E4-29.
    ExportUnsupported,
    // Story E3-21.
    /// `render.unsupported`: a valid v6 document that the module cannot
    /// draw yet (story E3-21): what the v6 projection refuses with
    /// `project.unsupported` until E4 draws it, such as a stroke or a page
    /// background that is not a solid paint, a text frame with an inset,
    /// justified text, or a paragraph whose alignment or line height
    /// differs from its story's defaults. `details.field` is the element,
    /// such as `/pages/0/elements/3`, or the page's background.
    RenderUnsupported,
    // Story E4-14: the text layout's own refusals of a valid `measureText`
    // request, each with `details.field` the source of the font at fault
    // but `layout.out_of_range`.
    /// `layout.font_unreadable`: a font whose bytes the store holds but
    /// which are not a TrueType, OpenType, WOFF or WOFF2 face;
    /// `details.field` is `/fonts/<i>/source/resource`.
    LayoutFontUnreadable,
    /// `layout.font_too_large`: a WOFF or WOFF2 face that unwraps, or says
    /// it unwraps, to more than the 50 MiB of a resource, or a collection
    /// whose first face takes more; `details.field` is
    /// `/fonts/<i>/source/resource`.
    LayoutFontTooLarge,
    /// `layout.out_of_range`: a shrink-to-fit frame laid out at a fixed
    /// `scale` outside 1 to 1000 permille; `details.field` is `/scale`. A
    /// frame's own lengths never reach it: the layout clamps a content box
    /// at 0 (story E4-10).
    LayoutOutOfRange,
    /// `layout.bitmap_pending`: a story that mixes the built-in bitmap face
    /// with an outline face, which the layout lays out from story E4-51
    /// (story E4-11 lays out a story in the face alone); `details.field` is
    /// `/fonts/<i>/source/builtin`.
    LayoutBitmapPending,
}

impl ErrorCode {
    /// Every code, in the order of `fixtures/engine-errors.json`.
    pub const ALL: [Self; 56] = [
        Self::RequestTooLarge,
        Self::RequestInvalidJson,
        Self::RequestEmptyBatch,
        Self::RequestTooManyDocuments,
        Self::DocumentInvalid,
        Self::DocumentLimitExceeded,
        Self::RenderTooLarge,
        Self::RenderResource,
        Self::RenderBarcode,
        Self::RenderQr,
        Self::RenderQrTooSmall,
        Self::RenderFont,
        Self::TemplateUnclosed,
        Self::TemplateUnknownField,
        Self::TemplateUnknownTransform,
        Self::TemplateTooLarge,
        Self::TemplateInvalidValue,
        Self::MaterializeInvalidDocument,
        Self::MaterializeTemplate,
        Self::MaterializeLimitExceeded,
        Self::BatchNoZones,
        Self::BatchDuplicateZone,
        Self::BatchUnknownZone,
        Self::SheetInvalidDpi,
        Self::SheetEmptyJob,
        Self::SheetEmptyLayout,
        Self::SheetInvalidLayoutId,
        Self::SheetInvalidPaper,
        Self::SheetInvalidGrid,
        Self::SheetSlotOutsidePaper,
        Self::SheetOverlappingSlots,
        Self::SheetInvalidFirstSlot,
        Self::SheetLabelSizeMismatch,
        Self::SheetRasterTooLarge,
        Self::SheetLimitExceeded,
        Self::SheetGeometryOverflow,
        Self::SheetInvalidDocument,
        Self::SheetRenderFailed,
        Self::PdfTooLarge,
        Self::PdfEncrypted,
        Self::PdfInvalid,
        Self::PdfEmpty,
        Self::LaPosteUnknownFormat,
        Self::LaPosteNotA4,
        Self::LaPosteNoStamps,
        Self::ResourceMissing,
        Self::ResourceHashMismatch,
        Self::ResourceTooLarge,
        Self::ResourceStoreFull,
        Self::PrintTooLarge,
        // Story E3-05.
        Self::ExportUnsupported,
        // Story E3-21.
        Self::RenderUnsupported,
        // Story E4-14.
        Self::LayoutFontUnreadable,
        Self::LayoutFontTooLarge,
        Self::LayoutOutOfRange,
        Self::LayoutBitmapPending,
    ];

    /// The dotted lower-case code.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequestTooLarge => "request.too_large",
            Self::RequestInvalidJson => "request.invalid_json",
            Self::RequestEmptyBatch => "request.empty_batch",
            Self::RequestTooManyDocuments => "request.too_many_documents",
            Self::DocumentInvalid => "document.invalid",
            Self::DocumentLimitExceeded => "document.limit_exceeded",
            Self::RenderTooLarge => "render.too_large",
            Self::RenderResource => "render.resource",
            Self::RenderBarcode => "render.barcode",
            Self::RenderQr => "render.qr",
            Self::RenderQrTooSmall => "render.qr_too_small",
            Self::RenderFont => "render.font",
            Self::TemplateUnclosed => "template.unclosed",
            Self::TemplateUnknownField => "template.unknown_field",
            Self::TemplateUnknownTransform => "template.unknown_transform",
            Self::TemplateTooLarge => "template.too_large",
            Self::TemplateInvalidValue => "template.invalid_value",
            Self::MaterializeInvalidDocument => "materialize.invalid_document",
            Self::MaterializeTemplate => "materialize.template",
            Self::MaterializeLimitExceeded => "materialize.limit_exceeded",
            Self::BatchNoZones => "batch.no_zones",
            Self::BatchDuplicateZone => "batch.duplicate_zone",
            Self::BatchUnknownZone => "batch.unknown_zone",
            Self::SheetInvalidDpi => "sheet.invalid_dpi",
            Self::SheetEmptyJob => "sheet.empty_job",
            Self::SheetEmptyLayout => "sheet.empty_layout",
            Self::SheetInvalidLayoutId => "sheet.invalid_layout_id",
            Self::SheetInvalidPaper => "sheet.invalid_paper",
            Self::SheetInvalidGrid => "sheet.invalid_grid",
            Self::SheetSlotOutsidePaper => "sheet.slot_outside_paper",
            Self::SheetOverlappingSlots => "sheet.overlapping_slots",
            Self::SheetInvalidFirstSlot => "sheet.invalid_first_slot",
            Self::SheetLabelSizeMismatch => "sheet.label_size_mismatch",
            Self::SheetRasterTooLarge => "sheet.raster_too_large",
            Self::SheetLimitExceeded => "sheet.limit_exceeded",
            Self::SheetGeometryOverflow => "sheet.geometry_overflow",
            Self::SheetInvalidDocument => "sheet.invalid_document",
            Self::SheetRenderFailed => "sheet.render_failed",
            Self::PdfTooLarge => "pdf.too_large",
            Self::PdfEncrypted => "pdf.encrypted",
            Self::PdfInvalid => "pdf.invalid",
            Self::PdfEmpty => "pdf.empty",
            Self::LaPosteUnknownFormat => "laposte.unknown_format",
            Self::LaPosteNotA4 => "laposte.not_a4",
            Self::LaPosteNoStamps => "laposte.no_stamps",
            Self::ResourceMissing => "resource.missing",
            Self::ResourceHashMismatch => "resource.hash_mismatch",
            Self::ResourceTooLarge => "resource.too_large",
            Self::ResourceStoreFull => "resource.store_full",
            Self::PrintTooLarge => "print.too_large",
            // Story E3-05.
            Self::ExportUnsupported => "export.unsupported",
            // Story E3-21.
            Self::RenderUnsupported => "render.unsupported",
            // Story E4-14.
            Self::LayoutFontUnreadable => "layout.font_unreadable",
            Self::LayoutFontTooLarge => "layout.font_too_large",
            Self::LayoutOutOfRange => "layout.out_of_range",
            Self::LayoutBitmapPending => "layout.bitmap_pending",
        }
    }

    /// The code's fixed English message: plain sentences, the same for
    /// every error of the code. The materialization and zone batch codes
    /// keep the messages the editor has shown for them. The message of
    /// `render.qr_too_small` holds `{dots}`, for the host to replace with
    /// the dots of its `details`, and that of `print.too_large` holds
    /// `{service}`, for the host to replace with the name of the service it
    /// sends the job to, which the module does not know.
    pub const fn message(self) -> &'static str {
        match self {
            Self::RequestTooLarge => "The request is larger than the label engine accepts.",
            Self::RequestInvalidJson => {
                "The request is not JSON of the form the label engine reads."
            }
            Self::RequestEmptyBatch => "The request holds no label.",
            Self::RequestTooManyDocuments => {
                "The request holds more labels or records than the label engine takes in one call."
            }
            Self::DocumentInvalid => "The label document is invalid.",
            Self::DocumentLimitExceeded => {
                "The label holds more elements, images or data than the label engine accepts."
            }
            Self::RenderTooLarge => "The label is too large to render.",
            Self::RenderResource => "An image in the label cannot be read.",
            Self::RenderBarcode => "A barcode's data cannot be encoded in its barcode type.",
            Self::RenderQr => "A QR code's data is not valid or is too long.",
            Self::RenderQrTooSmall => {
                "This QR code needs at least {dots} printer dots. Enlarge it or shorten its data."
            }
            Self::RenderFont => "An embedded font cannot be read.",
            Self::TemplateUnclosed => "A template expression is not closed.",
            Self::TemplateUnknownField => {
                "A template expression names a field that the record does not have."
            }
            Self::TemplateUnknownTransform => {
                "A template expression uses a transform that the label engine does not know."
            }
            Self::TemplateTooLarge => {
                "A template or its result is longer than the label engine accepts."
            }
            Self::TemplateInvalidValue => {
                "A template value is not a number or date that its transform can read."
            }
            Self::MaterializeInvalidDocument => "The label document is invalid.",
            Self::MaterializeTemplate => "A template expression could not be evaluated.",
            Self::MaterializeLimitExceeded => {
                "The materialized output exceeds the safe processing limits."
            }
            Self::BatchNoZones => "Batch layout requires at least one zone.",
            Self::BatchDuplicateZone => "A batch zone was selected more than once.",
            Self::BatchUnknownZone => "A selected batch zone no longer exists.",
            Self::SheetInvalidDpi => "The sheet resolution must be positive.",
            Self::SheetEmptyJob => "A sheet needs at least one label.",
            Self::SheetEmptyLayout => "The sheet layout has no slot.",
            Self::SheetInvalidLayoutId => "The sheet layout's identifier is empty or too long.",
            Self::SheetInvalidPaper => "The sheet's paper size must be positive.",
            Self::SheetInvalidGrid => "The sheet layout's grid is not valid.",
            Self::SheetSlotOutsidePaper => "A slot of the sheet layout is outside the paper.",
            Self::SheetOverlappingSlots => "Two slots of the sheet layout overlap.",
            Self::SheetInvalidFirstSlot => "The first slot is outside the sheet layout.",
            Self::SheetLabelSizeMismatch => "A label's size is not the size of the sheet's slots.",
            Self::SheetRasterTooLarge => "The sheet is too large to render.",
            Self::SheetLimitExceeded => {
                "The sheet has more slots, labels or pages than the label engine accepts."
            }
            Self::SheetGeometryOverflow => "The sheet's dimensions are too large to compute.",
            Self::SheetInvalidDocument => "A label of the sheet is invalid.",
            Self::SheetRenderFailed => "A label of the sheet could not be rendered.",
            Self::PdfTooLarge => "The PDF is larger than the label engine imports.",
            Self::PdfEncrypted => "Encrypted or password-protected PDFs cannot be imported.",
            Self::PdfInvalid => "The PDF is malformed or not supported.",
            Self::PdfEmpty => "The PDF has no page.",
            Self::LaPosteUnknownFormat => {
                "The La Poste sheet format is not one the label engine knows."
            }
            Self::LaPosteNotA4 => "A page of the La Poste PDF is not A4.",
            Self::LaPosteNoStamps => "The La Poste PDF holds no stamp.",
            Self::ResourceMissing => "A resource the call refers to is not in the label engine.",
            Self::ResourceHashMismatch => {
                "The resource's bytes do not have the SHA-256 the call gives."
            }
            Self::ResourceTooLarge => "The resource is larger than the label engine stores.",
            Self::ResourceStoreFull => "The label engine has no room for more images or fonts.",
            Self::PrintTooLarge => {
                "This design is too large to print through {service}. Use smaller images, or \
                 print from this device."
            }
            // Story E3-05.
            Self::ExportUnsupported => "This export format is not available yet.",
            // Story E3-21.
            Self::RenderUnsupported => {
                "This design is valid, but part of it cannot be previewed or printed until a later \
                 update draws it."
            }
            // Story E4-14.
            Self::LayoutFontUnreadable => {
                "A font of this text is not a TrueType, OpenType, WOFF or WOFF2 font."
            }
            Self::LayoutFontTooLarge => {
                "A font of this text is larger than the label engine accepts."
            }
            Self::LayoutOutOfRange => "The text's shrink-to-fit scale is out of range.",
            Self::LayoutBitmapPending => {
                "The label engine cannot lay out this text in the bitmap font yet."
            }
        }
    }
}

/// Where an error is: indices and a JSON pointer of property names and array
/// indices, never a value from the request. Every field is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ErrorDetails {
    /// Index of the item in the request: a label of a sheet, or a zone
    /// selection of a zone batch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
    /// Index of the page in the request, such as a page of a PDF.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Index of the action in a protocol plan; the Studio module plans
    /// nothing, so it never sets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<u32>,
    /// A JSON pointer into the document, such as `/elements/3`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The printer dots a QR code fitted to its box needs at least, for
    /// `render.qr_too_small` (story E3-02).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dots: Option<u32>,
    /// The limit a print job is over, for `print.too_large` (story E3-06), or
    /// a PDF, for `pdf.too_large` (story E3-51).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<Limit>,
    /// The bytes of JSON over the limit, for `print.too_large`: those of the
    /// document, or of the documents up to the first that takes the request
    /// over its limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u32>,
    /// The limit in bytes, for `print.too_large`.
    #[serde(rename = "limitBytes", skip_serializing_if = "Option::is_none")]
    pub limit_bytes: Option<u32>,
}

/// The limit an error is over, in `details.limit`: for `print.too_large`, the
/// limit of the service a print job goes to (story E3-06), written
/// `"request"` or `"document"`; for `pdf.too_large`, the limit of the
/// PDF module that an import ran out of (story E3-51), written `"memory"` or
/// `"time"`. The PDF module's exports give `"memory"` when an allocation
/// failed during the call; the package's JavaScript wrapper of the module
/// gives it when the module traps, and gives `"time"`. Native code gives
/// neither. Story E3-51 renamed it from `PrintLimit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Limit {
    /// The bytes of one request: the job's documents together.
    Request,
    /// The bytes of one document.
    Document,
    /// The memory of the PDF module's WebAssembly instance, 512 MiB.
    Memory,
    /// The time one call of the PDF module may take, 32 s.
    Time,
}

impl Limit {
    /// The limit as the wire error writes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Document => "document",
            Self::Memory => "memory",
            Self::Time => "time",
        }
    }
}

impl ErrorDetails {
    /// Whether no field is set, so that the wire error leaves `details` out.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The details of the item at `index` of the request.
    pub fn item(index: usize) -> Self {
        Self {
            item: u32::try_from(index).ok(),
            ..Self::default()
        }
    }

    /// The details of the page at `index` of the request.
    pub fn page(index: usize) -> Self {
        Self {
            page: u32::try_from(index).ok(),
            ..Self::default()
        }
    }

    /// The details of the document's element at `index`: its pointer.
    pub fn element(index: usize) -> Self {
        Self {
            field: Some(format!("/elements/{index}")),
            ..Self::default()
        }
    }
}

/// An error of an export: its code, its details and the text the exports
/// threw before story E2-36.
///
/// `Display` writes the code's fixed message, never the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioError {
    code: ErrorCode,
    details: ErrorDetails,
    text: String,
}

/// The wire error of section 8.2, as the bindings build it and
/// `fixtures/engine-errors.json` records it.
#[derive(Serialize)]
struct WireError<'a> {
    version: u8,
    code: &'static str,
    message: &'static str,
    #[serde(skip_serializing_if = "ErrorDetails::is_empty")]
    details: &'a ErrorDetails,
}

impl StudioError {
    /// An error of `code` without details, which stands for `text`.
    pub fn new(code: ErrorCode, text: impl Into<String>) -> Self {
        Self {
            code,
            details: ErrorDetails::default(),
            text: text.into(),
        }
    }

    /// The same error with `details`.
    pub fn with_details(mut self, details: ErrorDetails) -> Self {
        self.details = details;
        self
    }

    /// The error of a projection refused for one of the two codes of its
    /// own that an export of a v6 page rejects with (story E3-02):
    /// `render.qr`, or `render.qr_too_small` with the dots the QR code
    /// needs. Both give the element's pointer, such as
    /// `/pages/0/elements/3`, and stand for the projection error's text.
    /// Every other projection code is `None` here: the v6 functions of story
    /// E3-04 give each a code of their own (`v6.rs`), `render.unsupported`
    /// for what the projection cannot draw yet since story E3-21.
    pub fn from_projection(error: &ProjectError) -> Option<Self> {
        let code = match error.code {
            ProjectErrorCode::Qr => ErrorCode::RenderQr,
            ProjectErrorCode::QrTooSmall => ErrorCode::RenderQrTooSmall,
            _ => return None,
        };
        let field = match (error.page, error.element) {
            (Some(page), Some(element)) => Some(format!("/pages/{page}/elements/{element}")),
            _ => None,
        };
        Some(
            Self::new(code, error.to_string()).with_details(ErrorDetails {
                field,
                dots: error.dots,
                ..ErrorDetails::default()
            }),
        )
    }

    /// The error's code.
    pub fn code(&self) -> ErrorCode {
        self.code
    }

    /// The code's fixed message.
    pub fn message(&self) -> &'static str {
        self.code.message()
    }

    /// Where the error is.
    pub fn details(&self) -> &ErrorDetails {
        &self.details
    }

    /// The text the export threw for this error before story E2-36. It can
    /// hold request data, such as an element's id or a field name, so the
    /// bindings never send it.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The wire error as JSON: `version`, `code`, `message` and `details`
    /// when there are any.
    pub fn wire_json(&self) -> String {
        let wire = WireError {
            version: 1,
            code: self.code.as_str(),
            message: self.code.message(),
            details: &self.details,
        };
        // A struct of numbers and strings always serialises.
        serde_json::to_string(&wire).unwrap_or_default()
    }
}

impl fmt::Display for StudioError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for StudioError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every code is listed once, is dotted lower case (digits allowed after
    /// the first letter of each part) and fits the guard of mb-studio's
    /// `isEngineError`, and its message is plain sentences.
    #[test]
    fn codes_are_unique_dotted_and_bounded() {
        let mut seen = std::collections::BTreeSet::new();
        for code in ErrorCode::ALL {
            let text = code.as_str();
            assert!(seen.insert(text), "{text} listed twice");
            assert!(text.len() <= 64, "{text}");
            let (area, name) = text.split_once('.').unwrap();
            assert!(
                !area.is_empty() && !name.is_empty() && !name.contains('.'),
                "{text}"
            );
            assert!(
                text.bytes().all(|byte| byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || byte == b'.'
                    || byte == b'_'),
                "{text}"
            );
            let message = code.message();
            assert!(message.len() <= 1_024, "{text}");
            assert!(message.ends_with('.'), "{text}");
            assert!(
                message.starts_with(|c: char| c.is_ascii_uppercase()),
                "{text}"
            );
        }
    }

    /// `ALL` lists every variant at its own index: the match in `index` is
    /// exhaustive, so a new variant fails to compile until it has an index,
    /// and a variant left out of `ALL`, or listed out of place, fails here.
    #[test]
    fn all_lists_every_code_in_order() {
        const fn index(code: ErrorCode) -> usize {
            match code {
                ErrorCode::RequestTooLarge => 0,
                ErrorCode::RequestInvalidJson => 1,
                ErrorCode::RequestEmptyBatch => 2,
                ErrorCode::RequestTooManyDocuments => 3,
                ErrorCode::DocumentInvalid => 4,
                ErrorCode::DocumentLimitExceeded => 5,
                ErrorCode::RenderTooLarge => 6,
                ErrorCode::RenderResource => 7,
                ErrorCode::RenderBarcode => 8,
                ErrorCode::RenderQr => 9,
                ErrorCode::RenderQrTooSmall => 10,
                ErrorCode::RenderFont => 11,
                ErrorCode::TemplateUnclosed => 12,
                ErrorCode::TemplateUnknownField => 13,
                ErrorCode::TemplateUnknownTransform => 14,
                ErrorCode::TemplateTooLarge => 15,
                ErrorCode::TemplateInvalidValue => 16,
                ErrorCode::MaterializeInvalidDocument => 17,
                ErrorCode::MaterializeTemplate => 18,
                ErrorCode::MaterializeLimitExceeded => 19,
                ErrorCode::BatchNoZones => 20,
                ErrorCode::BatchDuplicateZone => 21,
                ErrorCode::BatchUnknownZone => 22,
                ErrorCode::SheetInvalidDpi => 23,
                ErrorCode::SheetEmptyJob => 24,
                ErrorCode::SheetEmptyLayout => 25,
                ErrorCode::SheetInvalidLayoutId => 26,
                ErrorCode::SheetInvalidPaper => 27,
                ErrorCode::SheetInvalidGrid => 28,
                ErrorCode::SheetSlotOutsidePaper => 29,
                ErrorCode::SheetOverlappingSlots => 30,
                ErrorCode::SheetInvalidFirstSlot => 31,
                ErrorCode::SheetLabelSizeMismatch => 32,
                ErrorCode::SheetRasterTooLarge => 33,
                ErrorCode::SheetLimitExceeded => 34,
                ErrorCode::SheetGeometryOverflow => 35,
                ErrorCode::SheetInvalidDocument => 36,
                ErrorCode::SheetRenderFailed => 37,
                ErrorCode::PdfTooLarge => 38,
                ErrorCode::PdfEncrypted => 39,
                ErrorCode::PdfInvalid => 40,
                ErrorCode::PdfEmpty => 41,
                ErrorCode::LaPosteUnknownFormat => 42,
                ErrorCode::LaPosteNotA4 => 43,
                ErrorCode::LaPosteNoStamps => 44,
                ErrorCode::ResourceMissing => 45,
                ErrorCode::ResourceHashMismatch => 46,
                ErrorCode::ResourceTooLarge => 47,
                ErrorCode::ResourceStoreFull => 48,
                ErrorCode::PrintTooLarge => 49,
                // Story E3-05.
                ErrorCode::ExportUnsupported => 50,
                // Story E3-21.
                ErrorCode::RenderUnsupported => 51,
                // Story E4-14.
                ErrorCode::LayoutFontUnreadable => 52,
                ErrorCode::LayoutFontTooLarge => 53,
                ErrorCode::LayoutOutOfRange => 54,
                ErrorCode::LayoutBitmapPending => 55,
            }
        }
        for (position, code) in ErrorCode::ALL.into_iter().enumerate() {
            assert_eq!(index(code), position, "{}", code.as_str());
        }
    }

    #[test]
    fn the_wire_error_leaves_out_empty_details() {
        let error = StudioError::new(ErrorCode::TemplateUnknownField, "unknown field: name");
        assert_eq!(
            error.wire_json(),
            r#"{"version":1,"code":"template.unknown_field","message":"A template expression names a field that the record does not have."}"#
        );
        assert_eq!(error.to_string(), error.message());
        let error = StudioError::new(
            ErrorCode::MaterializeTemplate,
            "template evaluation failed at element 3",
        )
        .with_details(ErrorDetails::element(3));
        assert_eq!(
            error.wire_json(),
            r#"{"version":1,"code":"materialize.template","message":"A template expression could not be evaluated.","details":{"field":"/elements/3"}}"#
        );
    }

    /// A fitted QR code with too few dots is `render.qr_too_small` with the
    /// dots it needs; a projection code of its own is no export's.
    #[test]
    fn a_projection_error_gives_the_dots_a_qr_code_needs() {
        let refused = |code| ProjectError {
            code,
            page: Some(1),
            element: Some(4),
            dots: (code == ProjectErrorCode::QrTooSmall).then_some(29),
        };
        let error = StudioError::from_projection(&refused(ProjectErrorCode::QrTooSmall)).unwrap();
        assert_eq!(
            error.wire_json(),
            r#"{"version":1,"code":"render.qr_too_small","message":"This QR code needs at least {dots} printer dots. Enlarge it or shorten its data.","details":{"field":"/pages/1/elements/4","dots":29}}"#
        );
        assert_eq!(
            error.text(),
            "render.qr_too_small: This QR code needs at least 29 printer dots. Enlarge it or \
             shorten its data. (page 1, element 4)"
        );
        let error = StudioError::from_projection(&refused(ProjectErrorCode::Qr)).unwrap();
        assert_eq!(error.code(), ErrorCode::RenderQr);
        assert_eq!(
            error.details().field.as_deref(),
            Some("/pages/1/elements/4")
        );
        assert_eq!(
            StudioError::from_projection(&refused(ProjectErrorCode::Unsupported)),
            None
        );
    }
}
