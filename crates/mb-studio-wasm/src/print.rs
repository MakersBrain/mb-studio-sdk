// SPDX-License-Identifier: AGPL-3.0-or-later
//! `projectForPrint` (story E3-06): the v5 documents of a print job, for the
//! local agent and the cloud, which take whole documents over HTTP and read
//! no v6 until C2. C2 deletes this module, its export and
//! `print.too_large`.
//!
//! Each document is a page of the v6 document projected in the form of the
//! agent and the cloud (`toSdkDocument`: `thermal` off, so a QR code fitted
//! to its box stays a native QR code), with every resource's `dataBase64`
//! written from the module's store, since neither service holds the store.
//! A v6 image may be 50 MB (story E3-04), so the documents can outgrow what
//! a service accepts: the caller gives the service's limits, and a job over
//! them is refused with `print.too_large` before any document is written,
//! so that nothing is sent.

use std::io;

use mb_studio_render::model::StudioDocument;
use mb_studio_render::template as templates;
use mb_studio_render::v5::Document;
use mb_studio_render::v5::limits::{ProcessingLimits, WireLimits};

use crate::v6::{
    CopiesWire, RecordSelectionWire, limits, parse, projected, selected_records, template_failure,
};
use crate::{
    ErrorCode, ErrorDetails, PrintLimit, StudioError, default_current_date, default_locale,
    enforce_json_wire, invalid_json,
};

/// The request limit by default: 6 MiB, mb-printer-cli's default
/// `max_document_bytes`. The agent holds a whole `/v1/jobs` body to it,
/// inside its 8 MiB request body limit, and the request JSON of a cloud job
/// when it receives it; the cloud itself refuses a request over 8 MiB. So
/// with the defaults a job is at most 6 MiB of request JSON on both routes.
pub const DEFAULT_REQUEST_BYTES: u64 = 6 * 1024 * 1024;
/// The document limit by default: 6 MiB, mb-printer-cli's default
/// `max_document_bytes`, which also bounds the body of its routes of one
/// document, such as validate, preview and export.
pub const DEFAULT_DOCUMENT_BYTES: u64 = 6 * 1024 * 1024;

/// The request of `projectForPrint`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PrintRequestWire {
    #[serde(default)]
    records: Option<RecordSelectionWire>,
    #[serde(default)]
    limits: PrintLimitsWire,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
}

/// The limits of the service the job goes to, in bytes of JSON.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PrintLimitsWire {
    #[serde(default = "default_request_bytes")]
    request_bytes: u64,
    #[serde(default = "default_document_bytes")]
    document_bytes: u64,
}

impl Default for PrintLimitsWire {
    fn default() -> Self {
        Self {
            request_bytes: DEFAULT_REQUEST_BYTES,
            document_bytes: DEFAULT_DOCUMENT_BYTES,
        }
    }
}

fn default_request_bytes() -> u64 {
    DEFAULT_REQUEST_BYTES
}

fn default_document_bytes() -> u64 {
    DEFAULT_DOCUMENT_BYTES
}

/// One document of the job as `projectForPrint` returns it: the v5
/// document, the record's copies when the document has a `quantityField`,
/// the record's index in the request when it names records, and the page.
#[derive(Debug, serde::Serialize)]
struct PrintDocumentWire<'a> {
    document: &'a Document,
    #[serde(skip_serializing_if = "Option::is_none")]
    copies: Option<CopiesWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<usize>,
    page: &'a str,
}

/// Counts the bytes written to it, so that a document's JSON is measured
/// without being kept.
struct Counter(usize);

impl io::Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The length of `document`'s JSON once its stored resources are written
/// into it: its JSON as it is, with the empty data of those resources, and
/// their base64, which JSON writes without escapes.
fn written_len(document: &Document) -> Result<usize, StudioError> {
    let mut counter = Counter(0);
    serde_json::to_writer(&mut counter, document).map_err(|error| {
        StudioError::new(ErrorCode::MaterializeLimitExceeded, error.to_string())
    })?;
    Ok(counter.0.saturating_add(document.stored_encoded_len()))
}

/// A job over `limit`: its `bytes` against `limit_bytes`, with the
/// document's index in the job for the document limit.
fn too_large(
    limit: PrintLimit,
    bytes: usize,
    limit_bytes: usize,
    item: Option<usize>,
) -> StudioError {
    let count = |bytes: usize| u32::try_from(bytes).unwrap_or(u32::MAX);
    StudioError::new(
        ErrorCode::PrintTooLarge,
        format!(
            "print job {} of {bytes} bytes exceeds the limit of {limit_bytes} bytes",
            limit.as_str()
        ),
    )
    .with_details(ErrorDetails {
        item: item.and_then(|item| u32::try_from(item).ok()),
        limit: Some(limit),
        bytes: Some(count(bytes)),
        limit_bytes: Some(count(limit_bytes)),
        ..ErrorDetails::default()
    })
}

/// A document of the job before its resources are written.
struct Projected {
    document: Document,
    copies: Option<CopiesWire>,
    record: Option<usize>,
    page: usize,
}

/// The documents of a job as they are projected, within its limits.
struct Job<'a> {
    profile: &'a str,
    pages: &'a [String],
    processing: ProcessingLimits,
    request_bytes: usize,
    document_bytes: usize,
    /// The documents so far as one JSON array: its brackets, then each
    /// document and the comma before it.
    total: usize,
    documents: Vec<Projected>,
}

impl Job<'_> {
    /// Projects each page of `filled`, the document filled with the record
    /// at `record` of the request, or as written, and adds it to the job,
    /// unless it takes the document or the request over its limit.
    fn add(
        &mut self,
        filled: &StudioDocument,
        copies: Option<CopiesWire>,
        record: Option<usize>,
    ) -> Result<(), StudioError> {
        for (page, id) in self.pages.iter().enumerate() {
            let document = projected(filled, id, self.profile, None, false, &self.processing)?;
            let length = written_len(&document)?;
            if length > self.document_bytes {
                return Err(too_large(
                    PrintLimit::Document,
                    length,
                    self.document_bytes,
                    Some(self.documents.len()),
                ));
            }
            let comma = usize::from(!self.documents.is_empty());
            self.total = self.total.saturating_add(comma).saturating_add(length);
            if self.total > self.request_bytes {
                return Err(too_large(
                    PrintLimit::Request,
                    self.total,
                    self.request_bytes,
                    None,
                ));
            }
            self.documents.push(Projected {
                document,
                copies,
                record,
                page,
            });
        }
        Ok(())
    }

    /// The job's documents as `projectForPrint` returns them, every stored
    /// resource written into its document, within the output limit.
    fn into_json(self) -> Result<String, StudioError> {
        let ceiling = self.processing.max_output_bytes;
        let mut output = String::from("[");
        for (index, mut entry) in self.documents.into_iter().enumerate() {
            entry.document.embed_stored_resources();
            let json = serde_json::to_string(&PrintDocumentWire {
                document: &entry.document,
                copies: entry.copies,
                record: entry.record,
                page: &self.pages[entry.page],
            })
            .map_err(|error| {
                StudioError::new(ErrorCode::MaterializeLimitExceeded, error.to_string())
            })?;
            if output.len().saturating_add(json.len()).saturating_add(2) > ceiling {
                return Err(StudioError::new(
                    ErrorCode::MaterializeLimitExceeded,
                    "encoded output exceeds processing limit",
                ));
            }
            if index > 0 {
                output.push(',');
            }
            output.push_str(&json);
        }
        output.push(']');
        Ok(output)
    }
}

/// `Engine.projectForPrint` until C2: the v5 documents of a print job for
/// the local agent and the cloud, which take whole documents, as JSON
/// `[{"document": ..., "copies": 2, "record": 0, "page": "page-1"}, ...]`.
///
/// `profile` names the output profile the job prints through, which must
/// have a `dpi`; the job prints its pages, every page of the document when
/// it lists none. `request_json` is `{"records": {"indices": [0, 1]},
/// "limits": {"requestBytes": 6291456, "documentBytes": 6291456}, "locale":
/// "fr", "currentDate": "2026-12-24"}`, every key optional:
///
/// - `records`, as `materialize` takes them (indices into `data.records`, or
///   rows): each record fills the document as
///   [`materialize_json`](crate::materialize_json) fills it and gives one
///   document for each page, each with `record`, the record's index in
///   `records`, and `copies`, its copies from the document's
///   `quantityField` (absent without one). Without `records` the pages print
///   as written, each `{{...}}` unsubstituted, and the entries have
///   neither. The entries follow the records, then the pages.
/// - `limits`, in bytes of JSON: `requestBytes` for the documents
///   together, written as one JSON array, and `documentBytes` for each
///   document. Both are 6 MiB when left out ([`DEFAULT_REQUEST_BYTES`] and
///   [`DEFAULT_DOCUMENT_BYTES`]), mb-printer-cli's default
///   `max_document_bytes`, which the agent applies to a whole `/v1/jobs`
///   body, from the browser or from the cloud. The caller passes a
///   `requestBytes` of at most the agent's value less what its request adds
///   around the documents, on both routes, and calls once for each request
///   it sends; `documentBytes` is the limit of the agent's routes of one
///   document, such as validate, preview and export. Each is a whole number
///   from 1 to 128 MiB.
/// - `locale` and `currentDate`, `en` and `1970-01-01` when left out.
///
/// Each page is projected with `thermal` off, the form of `toSdkDocument`,
/// its resources read from the store and validated within
/// [`limits`](crate::v6_limits). The sizes count each resource's base64 as
/// the document will carry it; only once every document is within the
/// limits is the data written, as canonical base64.
///
/// # Errors
///
/// `request.too_large`, `request.invalid_json`, `document.limit_exceeded`
/// and `document.invalid` as for [`render_page`](crate::render_page), and
/// `request.invalid_json` for a profile the document does not have or
/// without a `dpi`, and for limits outside 1 to 128 MiB;
/// `request.too_many_documents` for more than 1,000 records, or more than
/// 1,000 documents. Then, record by record and page by page: a `template.*`
/// code for a record that does not fill, with `item`, its index in the
/// request, and the field of its derived column or element; the errors of
/// the projection and `resource.missing` as for `render_page`; the
/// validation of the projected page; `print.too_large` with
/// `details.limit` `"document"` for a document over `documentBytes`, with
/// `bytes`, its size, `limitBytes`, the limit, and `item`, its index in the
/// result; and `print.too_large` with `details.limit` `"request"` once the
/// documents so far are over `requestBytes`, with `bytes`, their size, and
/// `limitBytes`. Last, `materialize.limit_exceeded` for a result over 128
/// MiB of JSON, which only limits near 128 MiB reach.
pub fn project_for_print_json(
    document: &[u8],
    profile: &str,
    request_json: &str,
) -> Result<String, StudioError> {
    enforce_json_wire(&[profile, request_json])?;
    let document = parse(document)?;
    let request: PrintRequestWire = serde_json::from_str(request_json).map_err(invalid_json)?;
    let processing = limits();
    let bounded = |bytes: u64| {
        usize::try_from(bytes)
            .ok()
            .filter(|bytes| (1..=processing.max_output_bytes).contains(bytes))
            .ok_or_else(|| {
                StudioError::new(
                    ErrorCode::RequestInvalidJson,
                    "print limits must be from 1 byte to the output limit",
                )
            })
    };
    let request_bytes = bounded(request.limits.request_bytes)?;
    let document_bytes = bounded(request.limits.document_bytes)?;
    let output = document
        .outputs
        .iter()
        .find(|output| output.id.as_str() == profile)
        .ok_or_else(|| {
            StudioError::new(
                ErrorCode::RequestInvalidJson,
                "the output profile is not in the document",
            )
        })?;
    let pages: Vec<String> = if output.pages.is_empty() {
        document
            .pages
            .iter()
            .map(|page| page.id.to_string())
            .collect()
    } else {
        output.pages.iter().map(|page| page.to_string()).collect()
    };
    let records = request
        .records
        .map(|selection| selected_records(&document, selection))
        .transpose()?;
    let count = records
        .as_ref()
        .map_or(1, Vec::len)
        .saturating_mul(pages.len());
    if count > WireLimits::default().max_request_documents as usize {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "print job contains too many documents",
        ));
    }
    let mut job = Job {
        profile,
        pages: &pages,
        processing,
        request_bytes,
        document_bytes,
        total: 2,
        documents: Vec::with_capacity(count),
    };
    match &records {
        None => job.add(&document, None, None)?,
        Some(records) => {
            let options = templates::Options {
                locale: &request.locale,
                current_date: &request.current_date,
            };
            for (item, record) in records.iter().enumerate() {
                let filled = templates::materialize(&document, record, options)
                    .map_err(|error| template_failure(&error, Some(item)))?;
                job.add(
                    &filled.document,
                    filled.quantity.map(CopiesWire::from),
                    Some(item),
                )?;
            }
        }
    }
    job.into_json()
}
