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
//!
//! The result is written once, into a buffer of its exact length: each
//! document straight into it, and each stored resource's base64 straight
//! from the store's bytes, without a copy of the base64 or of a document's
//! JSON on the way.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;

use base64::Engine as _;
use mb_studio_render::model::StudioDocument;
use mb_studio_render::template as templates;
use mb_studio_render::v5::Document;
use mb_studio_render::v5::document::{CoordinateSystem, Element, Field, Media, Resource};
use mb_studio_render::v5::limits::{ProcessingLimits, WireLimits};
use serde_json::Value;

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
#[derive(serde::Serialize)]
struct PrintDocumentWire<'a> {
    document: DocumentView<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    copies: Option<CopiesWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<usize>,
    page: &'a str,
}

/// The members of an entry after its document, for its length.
#[derive(serde::Serialize)]
struct EntryRestWire<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    copies: Option<CopiesWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record: Option<usize>,
    page: &'a str,
}

/// A v5 document as `Document` serialises, member for member, but for the
/// data of a stored resource, which it marks (see [`Data`]). It is built by
/// destructuring, so that a member added to `Document` or `Resource` fails
/// to compile here; `fixtures/engine-v6.json` pins the bytes.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DocumentView<'a> {
    version: u8,
    name: &'a str,
    media: &'a Media,
    coordinate_system: &'a CoordinateSystem,
    elements: &'a [Element],
    resources: Vec<ResourceView<'a>>,
    fields: &'a [Field],
    extensions: &'a BTreeMap<String, Value>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ResourceView<'a> {
    id: &'a str,
    media_type: &'a str,
    sha256: &'a str,
    data_base64: Data<'a>,
}

/// A resource's `dataBase64`: its own text, or, for the resource at an
/// index whose bytes the store holds, `""`, after noting where the opening
/// quote goes, for [`write_entry`] to write the base64 between the quotes.
enum Data<'a> {
    Inline(&'a str),
    Stored(usize, &'a Marks),
}

/// The output's length as the serialiser writes it, and where each stored
/// resource's data goes: the opening quote of its `""`, and its index.
#[derive(Default)]
struct Marks {
    written: Cell<usize>,
    at: RefCell<Vec<(usize, usize)>>,
}

impl serde::Serialize for Data<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Inline(text) => serializer.serialize_str(text),
            Self::Stored(index, marks) => {
                // serde_json has written the member's name and colon, so the
                // opening quote goes at the output's length.
                marks.at.borrow_mut().push((marks.written.get(), *index));
                serializer.serialize_str("")
            }
        }
    }
}

impl<'a> DocumentView<'a> {
    fn of(document: &'a Document, marks: &'a Marks) -> Self {
        let Document {
            version,
            name,
            media,
            coordinate_system,
            elements,
            resources,
            fields,
            extensions,
        } = document;
        Self {
            version: *version,
            name,
            media,
            coordinate_system,
            elements,
            resources: resources
                .iter()
                .enumerate()
                .map(|(index, resource)| {
                    let Resource {
                        id,
                        media_type,
                        sha256,
                        data_base64,
                        stored,
                    } = resource;
                    ResourceView {
                        id,
                        media_type,
                        sha256,
                        data_base64: match stored {
                            Some(_) => Data::Stored(index, marks),
                            None => Data::Inline(data_base64),
                        },
                    }
                })
                .collect(),
            fields,
            extensions,
        }
    }
}

/// The output as the serialiser writes it, keeping its length where the
/// marks read it.
struct Sink<'a> {
    output: &'a mut Vec<u8>,
    marks: &'a Marks,
}

impl io::Write for Sink<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.output.extend_from_slice(bytes);
        self.marks.written.set(self.output.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn unwritable(error: impl ToString) -> StudioError {
    StudioError::new(ErrorCode::MaterializeLimitExceeded, error.to_string())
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
    serde_json::to_writer(&mut counter, document).map_err(unwritable)?;
    Ok(counter.0.saturating_add(document.stored_encoded_len()))
}

/// Writes one entry at the end of `output`: its JSON with the stored data
/// left empty, straight into `output`, then the base64 of each stored
/// resource, from the store's bytes, between its quotes, moving only the
/// entry's JSON after the first of them.
fn write_entry(output: &mut Vec<u8>, entry: &Projected, page: &str) -> Result<(), StudioError> {
    let marks = Marks::default();
    marks.written.set(output.len());
    let wire = PrintDocumentWire {
        document: DocumentView::of(&entry.document, &marks),
        copies: entry.copies,
        record: entry.record,
        page,
    };
    serde_json::to_writer(
        Sink {
            output: &mut *output,
            marks: &marks,
        },
        &wire,
    )
    .map_err(unwritable)?;
    drop(wire);
    let at = marks.at.into_inner();
    let Some(&(first, _)) = at.first() else {
        return Ok(());
    };
    let tail = output.split_off(first + 1);
    let mut from = 0;
    for (quote, index) in at {
        let to = quote - first;
        output.extend_from_slice(&tail[from..to]);
        from = to;
        let Some(bytes) = entry.document.resources[index].stored.as_deref() else {
            continue;
        };
        let start = output.len();
        let length = base64::encoded_len(bytes.len(), true)
            .ok_or_else(|| unwritable("base64 length overflows"))?;
        output.resize(start + length, 0);
        base64::engine::general_purpose::STANDARD
            .encode_slice(bytes, &mut output[start..])
            .map_err(unwritable)?;
    }
    output.extend_from_slice(&tail[from..]);
    Ok(())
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
    /// resource written into its document, within the output limit, in one
    /// buffer of the result's length.
    fn into_json(self) -> Result<String, StudioError> {
        // `total` holds the brackets, the commas between entries and each
        // document. Each entry adds `{"document":`, a comma, and its other
        // members, which `EntryRestWire` writes after an opening brace.
        let mut length = self.total;
        for entry in &self.documents {
            let mut rest = Counter(0);
            let wire = EntryRestWire {
                copies: entry.copies,
                record: entry.record,
                page: &self.pages[entry.page],
            };
            serde_json::to_writer(&mut rest, &wire).map_err(unwritable)?;
            length = length.saturating_add(rest.0).saturating_add(12);
        }
        if length > self.processing.max_output_bytes {
            return Err(StudioError::new(
                ErrorCode::MaterializeLimitExceeded,
                "encoded output exceeds processing limit",
            ));
        }
        let mut output = Vec::with_capacity(length);
        output.push(b'[');
        for (index, entry) in self.documents.iter().enumerate() {
            if index > 0 {
                output.push(b',');
            }
            write_entry(&mut output, entry, &self.pages[entry.page])?;
        }
        output.push(b']');
        debug_assert_eq!(output.len(), length);
        String::from_utf8(output).map_err(unwritable)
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
/// limits is the data written, as canonical base64, straight from the
/// store's bytes into the result.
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
