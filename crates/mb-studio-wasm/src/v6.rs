// SPDX-License-Identifier: AGPL-3.0-or-later
//! The `Engine` methods on v6 documents (story E3-04): [`render_page`],
//! [`measure_json`], [`materialize_json`], [`plan_zone_batch_v6_json`] and
//! [`materialize_zone_batch_v6_json`], over the projection of
//! `mb_studio_render::project` (stories E3-01 and E3-02) and the templates of
//! `mb_studio_render::template` (story E3-03), and the two methods of the
//! inline host that E3-22 needs, [`fields_json`] and [`resolve_record_json`].
//!
//! Each takes the document as the UTF-8 bytes of its JSON, as `validate`
//! does, so that the editor can cut it at the 16 MiB of a document
//! (`boundDocument`); its other arguments are JSON text. The document is
//! read as I-JSON, held to the document limits of `validate` (pages,
//! elements, resources) and to the schema, then read with the model types,
//! as the first steps of `validate`, but without the rules: a call's
//! document may hold the `dataBase64` of some resources and not of others
//! (the resources the store refused travel in the call, story E2-47), which
//! neither container of `validate` allows (rule 7), and a materialized
//! document need not validate again. The schema bounds every number the v5
//! code computes with, so that a value the model types hold but the schema
//! refuses, such as a text size of 2^31 micrometres, does not overflow the
//! v5 arithmetic or keep it busy for seconds (found in the review of story
//! E3-04). The projected v5 document is validated before it is drawn.
//!
//! A resource whose `dataBase64` is absent or empty is read from the
//! module's store by its SHA-256, as for a v5 document; one the store lacks
//! is `resource.missing` with the field of its data in the v6 document, such
//! as `/resources/2/dataBase64`. The bytes the store stands in for are not
//! counted in the input limit: a package keeps its resources apart from its
//! `document.json` (X3), so a store-backed v6 document is not a flat one
//! with its data left out.
//!
//! The v5 code is called with its limits but the two resource byte limits,
//! which take the 50 MiB of a resource that the store and a package accept
//! (question 12 of mb-studio's `docs/stories/e3-editor-v6.md`): see
//! [`limits`].

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use mb_studio_render::model::{self, OutputProfile, StudioDocument};
use mb_studio_render::project::{ProjectError, ProjectErrorCode, ProjectOptions, project_page};
use mb_studio_render::store::{MAX_RESOURCE_BYTES, ResourceStore};
use mb_studio_render::template::{self as templates, MaterializeError, Quantity, ZoneBatchError};
use mb_studio_render::v5::document::Bounds;
use mb_studio_render::v5::{Document, limits::ProcessingLimits, limits::WireLimits, render};
use serde_json::Value;

use crate::{
    BUILD_INFO, ErrorCode, ErrorDetails, PageMedia, STORE, StudioError, bounded_json,
    default_current_date, default_locale, enforce_json_wire, export_error, invalid_document,
    invalid_json, render_error, template_code,
};

/// The limits of the v6 functions: the v5 limits
/// ([`ProcessingLimits::default`]) but the two resource byte limits, which
/// take a resource of 50 MiB ([`MAX_RESOURCE_BYTES`]), the most the store
/// and a package accept (story E3-04, question 12: "50 MB per resource,
/// decoded or not"). The v5 code counts a resource's base64 length against
/// `max_resource_bytes` and estimates its bytes from that length against
/// `max_decoded_resource_bytes`, so the two are the base64 length of 50 MiB
/// and the estimate the v5 code makes of it: 50 MiB rounded up to whole
/// groups of three bytes. The pixel limits stay: an image over 25
/// megapixels is `render.resource`, a page over 100 megapixels
/// `render.too_large`. A page's resources together stay within
/// `max_output_bytes`, 128 MiB of base64, beside the 256 MiB of the store.
#[must_use]
pub fn limits() -> ProcessingLimits {
    let groups = MAX_RESOURCE_BYTES.div_ceil(3);
    ProcessingLimits {
        max_resource_bytes: groups * 4,
        max_decoded_resource_bytes: groups * 3,
        ..ProcessingLimits::default()
    }
}

/// The dpi of a measurement through a profile without one: only `thermal`
/// and `image` profiles must have one.
const MEASURE_DPI: u16 = 300;

/// A record of a call: an index into the document's `data.records`, or a row
/// the document does not store (`RenderOptions.record`).
#[derive(Debug, serde::Deserialize)]
#[serde(untagged)]
enum RecordWire {
    Index(u64),
    Row(BTreeMap<String, String>),
}

/// `RenderOptions` of mb-studio's `engine/engine.ts`, with the locale and the
/// date a record is filled in.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RenderOptionsWire {
    dpi: NonZeroU16,
    profile: String,
    #[serde(default)]
    record: Option<RecordWire>,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
}

/// `MeasureOptions`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MeasureOptionsWire {
    profile: String,
    #[serde(default)]
    pages: Option<Vec<String>>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IndicesWire {
    indices: Vec<u64>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RowsWire {
    rows: Vec<BTreeMap<String, String>>,
}

/// `RecordSelection`: indices into `data.records`, or rows.
#[derive(Debug, serde::Deserialize)]
#[serde(untagged)]
pub(crate) enum RecordSelectionWire {
    Indices(IndicesWire),
    Rows(RowsWire),
}

/// `MaterializeRequest`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MaterializeRequestWire {
    records: RecordSelectionWire,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
}

/// `ZoneBatchRequest`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ZoneBatchRequestWire {
    record_count: u32,
    zones: Vec<String>,
}

/// `ZoneBatchMaterializeRequest`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ZoneBatchMaterializeRequestWire {
    records: RecordSelectionWire,
    zones: Vec<String>,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
}

/// The options of `resolveRecord`: the locale and date of `EvaluationContext`,
/// and `lenient`, `resolveRecord`'s lenient mode.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ResolveOptionsWire {
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
    #[serde(default)]
    lenient: bool,
}

/// A rendered v6 page, as `renderPage` returns it (`RgbaImage` of mb-studio's
/// `engine/engine.ts`): sRGB with straight alpha, four bytes a pixel, rows
/// top to bottom without padding, as `ImageData` holds them; black and
/// white, opaque, since every page is drawn in one bit until E4. It keeps
/// the page's media in micrometres for the printer side, as `MonoPage`
/// does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaPage {
    pub width: u32,
    pub height: u32,
    pub dpi: u16,
    pub pixels: Vec<u8>,
    pub media: PageMedia,
}

/// `MeasuredElement`.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasuredElementWire {
    element: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    zone: Option<String>,
    bounds: Bounds,
}

/// `MeasuredPage`.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasuredPageWire {
    page: String,
    elements: Vec<MeasuredElementWire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_bounds: Option<Bounds>,
}

/// `MeasureResult`.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasureResultWire {
    pages: Vec<MeasuredPageWire>,
    layout_version: String,
}

/// A record's copies, as `materialize` writes them: a whole number from 0 to
/// 100, or `"invalid"`.
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(untagged)]
pub(crate) enum CopiesWire {
    Count(u8),
    Invalid(&'static str),
}

impl From<Quantity> for CopiesWire {
    fn from(quantity: Quantity) -> Self {
        match quantity {
            Quantity::Copies(count) => Self::Count(count),
            Quantity::Invalid => Self::Invalid("invalid"),
        }
    }
}

/// One record's document as `materialize` returns it, with its copies when
/// the document has a `quantityField`.
#[derive(Debug, serde::Serialize)]
struct MaterializedWire<'a> {
    document: &'a StudioDocument,
    #[serde(skip_serializing_if = "Option::is_none")]
    copies: Option<CopiesWire>,
}

/// `fields`: E3-03's `Fields`.
#[derive(Debug, serde::Serialize)]
struct FieldsWire<'a> {
    placeholders: &'a [String],
    inputs: &'a [String],
    derived: Vec<DerivedWire<'a>>,
}

#[derive(Debug, serde::Serialize)]
struct DerivedWire<'a> {
    name: &'a str,
    expression: &'a str,
}

/// The layout version of [`measure_json`]: the v5 layout's, with the build
/// of this module, so that it changes with the SDK build.
#[must_use]
pub fn layout_version() -> String {
    format!(
        "{}+{}-{}-{}{}",
        render::LAYOUT_VERSION,
        BUILD_INFO.name,
        BUILD_INFO.version,
        BUILD_INFO.commit,
        if BUILD_INFO.dirty { "-dirty" } else { "" }
    )
}

/// A v6 document of a call: at most the 16 MiB of a document
/// (`request.too_large`), I-JSON (`request.invalid_json`), within the page,
/// element and resource limits of `validate` (`document.limit_exceeded`),
/// valid against the schema (`document.invalid`, with the field of the
/// first fault), and read with the model types (`request.invalid_json`), in
/// the order `validate` checks them.
pub(crate) fn parse(json: &[u8]) -> Result<StudioDocument, StudioError> {
    if json.len() > model::MAX_DOCUMENT_BYTES {
        return Err(StudioError::new(
            ErrorCode::RequestTooLarge,
            "request exceeds encoded input limit",
        ));
    }
    let value = model::parse_document_json(json)
        .map_err(|error| StudioError::new(ErrorCode::RequestInvalidJson, error.message))?;
    let count = |key: &str| value.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let elements = value
        .get("pages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|page| {
            page.get("elements")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        })
        .fold(0usize, usize::saturating_add);
    let limits = model::DocumentLimits::default();
    if count("pages") > limits.max_pages
        || elements > limits.max_elements
        || count("resources") > limits.max_resources
    {
        return Err(StudioError::new(
            ErrorCode::DocumentLimitExceeded,
            "document exceeds the page, element or resource limits",
        ));
    }
    if let Some(error) = model::check_schema(&value).into_iter().next() {
        return Err(StudioError::new(
            ErrorCode::DocumentInvalid,
            format!("document does not match the v6 schema: {}", error.message),
        )
        .with_details(ErrorDetails {
            field: error.details.field,
            ..ErrorDetails::default()
        }));
    }
    serde_json::from_value(value).map_err(invalid_json)
}

/// The pointer of the data of the document's resource whose SHA-256 is
/// `sha256`.
fn resource_field(document: &StudioDocument, sha256: &str) -> Option<String> {
    document
        .resources
        .iter()
        .position(|resource| resource.sha256.as_str() == sha256)
        .map(|index| format!("/resources/{index}/dataBase64"))
}

/// The pointer of an element.
fn element_field(page: usize, element: usize) -> String {
    format!("/pages/{page}/elements/{element}")
}

/// A projection that fails: `render.qr` and `render.qr_too_small` as
/// [`StudioError::from_projection`] gives them; `resource.missing` for a
/// cropped image whose bytes neither the document nor the store holds, at
/// its data; `render.resource` for one whose size cannot be read;
/// `render.too_large` for a value outside what v5 holds;
/// `render.unsupported` for what v5 cannot draw yet in a valid document,
/// until E4 (story E3-21), at the element or, for a page background that is
/// not a solid paint, at the page's `background`; `document.invalid` for a
/// reference to nothing; and `request.invalid_json` for a page or profile
/// the document lacks. Each but the last has the element's pointer where
/// the projection names one.
fn projection_error(error: &ProjectError, document: &StudioDocument) -> StudioError {
    if let Some(error) = StudioError::from_projection(error) {
        return error;
    }
    let element = match (error.page, error.element) {
        (Some(page), Some(element)) => Some((page, element)),
        _ => None,
    };
    let at = element.map(|(page, element)| element_field(page, element));
    let (code, field) = match error.code {
        ProjectErrorCode::UnknownPage
        | ProjectErrorCode::UnknownProfile
        | ProjectErrorCode::NoDpi => (ErrorCode::RequestInvalidJson, None),
        ProjectErrorCode::ResourceMissing => {
            let data = element
                .and_then(|(page, element)| document.pages.get(page)?.elements.get(element))
                .and_then(|element| match element {
                    model::Element::Image { resource, .. }
                    | model::Element::Svg { resource, .. } => resource_field(document, resource),
                    _ => None,
                });
            (ErrorCode::ResourceMissing, data.or(at))
        }
        ProjectErrorCode::ImageSize => (ErrorCode::RenderResource, at),
        ProjectErrorCode::OutOfRange => (ErrorCode::RenderTooLarge, at),
        // A valid document that v5 cannot draw yet (story E3-21): the page's
        // background is the one refusal that names no element.
        ProjectErrorCode::Unsupported => (
            ErrorCode::RenderUnsupported,
            at.or_else(|| error.page.map(|page| format!("/pages/{page}/background"))),
        ),
        _ => (ErrorCode::DocumentInvalid, at),
    };
    StudioError::new(code, error.to_string()).with_details(ErrorDetails {
        field,
        ..ErrorDetails::default()
    })
}

/// A template that fails: its `template.*` code, with the derived column's
/// expression or the element as the field, and `item`, the record's index in
/// the call, where the call takes several.
pub(crate) fn template_failure(error: &MaterializeError, item: Option<usize>) -> StudioError {
    let field = match error {
        MaterializeError::Derived { index, .. } => format!("/data/derived/{index}/expression"),
        MaterializeError::Element { page, element, .. } => element_field(*page, *element),
    };
    StudioError::new(template_code(error.template_error()), error.to_string()).with_details(
        ErrorDetails {
            item: item.and_then(|item| u32::try_from(item).ok()),
            field: Some(field),
            ..ErrorDetails::default()
        },
    )
}

/// A zone batch that fails, with the codes of the v5 zone batch.
fn zone_batch_error(error: &ZoneBatchError) -> StudioError {
    let text = error.to_string();
    match error {
        ZoneBatchError::NoZones => StudioError::new(ErrorCode::BatchNoZones, text),
        ZoneBatchError::DuplicateZone { index } => {
            StudioError::new(ErrorCode::BatchDuplicateZone, text)
                .with_details(ErrorDetails::item(*index))
        }
        ZoneBatchError::UnknownZone { index } => {
            StudioError::new(ErrorCode::BatchUnknownZone, text)
                .with_details(ErrorDetails::item(*index))
        }
        ZoneBatchError::LimitExceeded => {
            StudioError::new(ErrorCode::MaterializeLimitExceeded, text)
        }
        ZoneBatchError::Record { record, source } => template_failure(source, Some(*record)),
    }
}

/// The record at `index` of the document's `data.records`.
fn stored_record(
    document: &StudioDocument,
    index: u64,
) -> Result<BTreeMap<String, String>, StudioError> {
    usize::try_from(index)
        .ok()
        .and_then(|index| document.data.as_ref()?.records.get(index))
        .map(|record| {
            record
                .iter()
                .map(|(key, value)| (key.clone(), value.as_str().to_owned()))
                .collect()
        })
        .ok_or_else(|| {
            StudioError::new(
                ErrorCode::RequestInvalidJson,
                format!("record {index} is not a record of the document"),
            )
        })
}

/// The records a selection names: at most the 1,000 of a call
/// (`request.too_many_documents`).
pub(crate) fn selected_records(
    document: &StudioDocument,
    selection: RecordSelectionWire,
) -> Result<Vec<BTreeMap<String, String>>, StudioError> {
    let count = match &selection {
        RecordSelectionWire::Indices(selection) => selection.indices.len(),
        RecordSelectionWire::Rows(selection) => selection.rows.len(),
    };
    if count > WireLimits::default().max_request_documents as usize {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "materialization request contains too many records",
        ));
    }
    match selection {
        RecordSelectionWire::Indices(selection) => selection
            .indices
            .iter()
            .map(|index| stored_record(document, *index))
            .collect(),
        RecordSelectionWire::Rows(selection) => Ok(selection.rows),
    }
}

/// Whether `profile` prints in black and white: its colour space is `mono`.
fn is_mono(profile: &OutputProfile) -> bool {
    serde_json::to_value(profile.colour.space).is_ok_and(|space| space == "mono")
}

/// The page whose id is `page` projected through the profile whose id is
/// `profile`, at `dpi` when the profile has none, in the form the editor
/// prints (`thermal`) or the form of the local agent and the cloud, its
/// resources read from the store and validated within [`limits`].
pub(crate) fn projected(
    document: &StudioDocument,
    page: &str,
    profile: &str,
    dpi: Option<u16>,
    thermal: bool,
    limits: &ProcessingLimits,
) -> Result<Document, StudioError> {
    STORE.with(|store| {
        projected_in(
            &store.borrow(),
            document,
            page,
            profile,
            dpi,
            thermal,
            limits,
        )
    })
}

/// [`projected`], its resources read from `store` instead of the module's
/// store: the v6 export (story E3-05) projects through a copy of it that
/// also holds the document's inline resources.
pub(crate) fn projected_in(
    store: &ResourceStore,
    document: &StudioDocument,
    page: &str,
    profile: &str,
    dpi: Option<u16>,
    thermal: bool,
    limits: &ProcessingLimits,
) -> Result<Document, StudioError> {
    let mut projected = project_page(
        document,
        page,
        profile,
        &ProjectOptions {
            dpi,
            thermal,
            store: Some(store),
        },
    )
    .map_err(|error| projection_error(&error, document))?;
    projected.resolve_resources(store).map_err(|missing| {
        let field = projected
            .resources
            .get(missing.index)
            .and_then(|resource| resource_field(document, &resource.sha256));
        StudioError::new(
            ErrorCode::ResourceMissing,
            format!(
                "resource missing from the store: {}",
                field.as_deref().unwrap_or_default()
            ),
        )
        .with_details(ErrorDetails {
            field,
            ..ErrorDetails::default()
        })
    })?;
    projected
        .validate_with_limits(limits)
        .map_err(|errors| invalid_document(&errors))?;
    Ok(projected)
}

/// `Engine.renderPage`: the page whose id is `page`, drawn through the output
/// profile `options_json` names (`RenderOptions`: `{"dpi": 203, "profile":
/// "thermal"}`, with `record`, an index into `data.records` or a row, and
/// `locale` and `currentDate` to fill it in).
///
/// With a record, the document is first filled with it as [`materialize_json`]
/// fills it; without one the page is drawn as written, each `{{...}}`
/// unsubstituted, as a design prints without a record. The page is
/// projected in the form the editor prints and rendered as
/// [`render_mono_page`](crate::render_mono_page) renders a v5 page, within
/// [`limits`]: a `mono` profile at its own dpi (the dpi of `options_json`
/// when it has none), any other profile in black and white too, at the dpi
/// of `options_json`, as every preview and export is one bit until E4.
///
/// # Errors
///
/// `request.too_large` for a document over 16 MiB or arguments over the
/// encoded input limit; `request.invalid_json` for a document that is not
/// I-JSON or does not read as the model types, options that do not parse or
/// have another key, a record index the document does not have, or a page
/// or profile it does not have; `document.limit_exceeded` over the document
/// limits; `document.invalid` for a document the schema refuses; a
/// `template.*` code where the record does not fill the document, with the
/// field of the derived column or element; then the errors of the
/// projection (`render.qr` and `render.qr_too_small`; `resource.missing`
/// and `render.resource` for a cropped image whose bytes are missing or
/// whose size cannot be read; `render.too_large` for a value outside what
/// v5 holds; `render.unsupported` for what v5 cannot draw yet, until E4;
/// `document.invalid` for a reference to nothing), `resource.missing`;
/// `render.too_large` for a page whose RGBA pixels would take more than the
/// 128 MiB of an output, before it is drawn; then the validation of the
/// projected page and its render.
pub fn render_page(
    document: &[u8],
    page: &str,
    options_json: &str,
) -> Result<RgbaPage, StudioError> {
    let limits = limits();
    let projected = render_projection(document, page, options_json, &limits)?;
    // Four bytes a dot: a page whose RGBA would be over the output limit is
    // refused before it is drawn, as the canvas is the page's dots.
    let dots = |micrometres| {
        u64::try_from(render::micrometres_to_dots(
            micrometres,
            projected.media.dpi,
        ))
        .ok()
    };
    let length = dots(projected.media.width)
        .zip(dots(projected.media.height))
        .and_then(|(width, height)| width.checked_mul(height)?.checked_mul(4))
        .and_then(|length| usize::try_from(length).ok())
        .filter(|length| *length <= limits.max_output_bytes)
        .ok_or_else(|| export_error("RGBA page exceeds processing limit"))?;
    let raster = render::render_with_limits(
        &projected,
        render::options_for_document(&projected),
        &limits,
    )
    .map_err(render_error)?;
    let mut pixels = Vec::with_capacity(length);
    for &dot in &raster.pixels {
        pixels.extend_from_slice(if dot == 0 {
            &[255, 255, 255, 255]
        } else {
            &[0, 0, 0, 255]
        });
    }
    Ok(RgbaPage {
        width: raster.width,
        height: raster.height,
        dpi: projected.media.dpi,
        pixels,
        media: PageMedia {
            width_um: projected.media.width,
            height_um: projected.media.height,
            continuous: projected.media.continuous,
        },
    })
}

/// The page [`render_page`] draws, projected and validated within `limits`:
/// the document read, filled with the record of `options_json`, and the
/// page projected through its profile at the dpi [`render_page`] says.
/// `renderMonoPageV6` (story E3-05) draws the same page.
pub(crate) fn render_projection(
    document: &[u8],
    page: &str,
    options_json: &str,
    limits: &ProcessingLimits,
) -> Result<Document, StudioError> {
    enforce_json_wire(&[page, options_json])?;
    let mut document = parse(document)?;
    let options: RenderOptionsWire = serde_json::from_str(options_json).map_err(invalid_json)?;
    if let Some(record) = options.record {
        let record = match record {
            RecordWire::Index(index) => stored_record(&document, index)?,
            RecordWire::Row(row) => row,
        };
        document = templates::materialize(
            &document,
            &record,
            templates::Options {
                locale: &options.locale,
                current_date: &options.current_date,
            },
        )
        .map_err(|error| template_failure(&error, None))?
        .document;
    }
    if let Some(profile) = document
        .outputs
        .iter_mut()
        .find(|profile| profile.id.as_str() == options.profile)
        && !is_mono(profile)
    {
        profile.dpi = None;
    }
    projected(
        &document,
        page,
        &options.profile,
        Some(options.dpi.get()),
        true,
        limits,
    )
}

/// `Engine.measure`: the laid-out bounds of the elements of each page, as
/// `MeasureResult` of mb-studio's `engine/engine.ts` (JSON `{"pages": [{"page",
/// "elements": [{"element", "zone", "bounds"}], "contentBounds"}],
/// "layoutVersion"}`), through the profile `options_json` names
/// (`MeasureOptions`, `{"profile": "thermal", "pages": ["page-1"]}`; without
/// `pages`, the profile's pages, every page when it lists none).
///
/// Each page is projected as [`render_page`] projects it, at its profile's
/// dpi or, for a profile without one, 300 dpi, and measured as
/// `measureDocument` measures a v5 document: an element's `bounds`, in
/// micrometres, are those of its ink, each placement in a zone that clones
/// another apart, with the zone's id. `layoutVersion` is [`layout_version`].
///
/// # Errors
///
/// Those of [`render_page`] but the record's; a profile the document does
/// not have, or more pages than the document has, is
/// `request.invalid_json`.
pub fn measure_json(document: &[u8], options_json: &str) -> Result<String, StudioError> {
    enforce_json_wire(&[options_json])?;
    let document = parse(document)?;
    let options: MeasureOptionsWire = serde_json::from_str(options_json).map_err(invalid_json)?;
    let profile = document
        .outputs
        .iter()
        .find(|profile| profile.id.as_str() == options.profile)
        .ok_or_else(|| {
            StudioError::new(
                ErrorCode::RequestInvalidJson,
                "the output profile is not in the document",
            )
        })?;
    let pages: Vec<String> = match options.pages {
        Some(pages) => pages,
        None if !profile.pages.is_empty() => {
            profile.pages.iter().map(|page| page.to_string()).collect()
        }
        None => document
            .pages
            .iter()
            .map(|page| page.id.to_string())
            .collect(),
    };
    // Each page is measured once a call: a longer list names a page twice or
    // one the document lacks.
    if pages.len() > document.pages.len() {
        return Err(StudioError::new(
            ErrorCode::RequestInvalidJson,
            "measure options name more pages than the document has",
        ));
    }
    let limits = limits();
    let mut measured = Vec::with_capacity(pages.len());
    for page in pages {
        let projected = projected(
            &document,
            &page,
            &options.profile,
            Some(MEASURE_DPI),
            true,
            &limits,
        )?;
        let measurement = render::measure_with_limits(&projected, &limits).map_err(render_error)?;
        measured.push(MeasuredPageWire {
            page,
            elements: measurement
                .elements
                .into_iter()
                .map(|element| MeasuredElementWire {
                    element: element.source_element_id,
                    zone: element.zone_id,
                    bounds: element.bounds,
                })
                .collect(),
            content_bounds: measurement.content_bounds,
        });
    }
    bounded_json(
        &MeasureResultWire {
            pages: measured,
            layout_version: layout_version(),
        },
        limits.max_output_bytes,
        ErrorCode::RenderTooLarge,
    )
}

/// `Engine.materialize`: one document per record of the request
/// (`MaterializeRequest`, `{"records": {"indices": [0, 1]}, "locale": "fr",
/// "currentDate": "2026-12-24"}`, or `{"rows": [{...}]}` for rows the
/// document does not store), as `mb_studio_render::template::materialize`
/// fills it: JSON `[{"document": ..., "copies": 2}, ...]`, in the records'
/// order. `copies` is the record's copy count from the document's
/// `quantityField`, a whole number from 0 to 100 or `"invalid"`, which the
/// batch refuses; it is absent without a `quantityField`. A locale and date
/// left out are `en` and `1970-01-01`.
///
/// # Errors
///
/// `request.too_large`, `request.invalid_json` (a record index the document
/// does not have included), `document.limit_exceeded` and `document.invalid`
/// as for [`render_page`]; `request.too_many_documents` for more than 1,000
/// records; a `template.*` code for the first record that does not fill,
/// with `item`, its index in the request, and the field of its derived
/// column or element; `materialize.limit_exceeded` for documents over 128
/// MiB of JSON.
pub fn materialize_json(document: &[u8], request_json: &str) -> Result<String, StudioError> {
    enforce_json_wire(&[request_json])?;
    let document = parse(document)?;
    let request: MaterializeRequestWire =
        serde_json::from_str(request_json).map_err(invalid_json)?;
    let records = selected_records(&document, request.records)?;
    let options = templates::Options {
        locale: &request.locale,
        current_date: &request.current_date,
    };
    let limit = limits().max_output_bytes;
    let mut output = String::from("[");
    for (item, record) in records.iter().enumerate() {
        let filled = templates::materialize(&document, record, options)
            .map_err(|error| template_failure(&error, Some(item)))?;
        let entry = MaterializedWire {
            document: &filled.document,
            copies: filled.quantity.map(CopiesWire::from),
        };
        let json = serde_json::to_string(&entry).map_err(|error| {
            StudioError::new(ErrorCode::MaterializeLimitExceeded, error.to_string())
        })?;
        if output.len().saturating_add(json.len()).saturating_add(2) > limit {
            return Err(StudioError::new(
                ErrorCode::MaterializeLimitExceeded,
                "encoded output exceeds processing limit",
            ));
        }
        if item > 0 {
            output.push(',');
        }
        output.push_str(&json);
    }
    output.push(']');
    Ok(output)
}

/// `Engine.planZoneBatch` on a v6 document: where each record goes
/// (`ZoneBatchRequest`, `{"recordCount": 5, "zones": ["a", "b"]}`), as
/// `mb_studio_render::template::plan_zone_batch` plans it: JSON `{"pageCount":
/// 3, "placements": [{"record": 0, "page": 0, "zone": "a"}, ...]}`, the plan
/// the v5 `planZoneBatch` gives for the same count and zones. Until the v5
/// exports go, it is exported as `planZoneBatchV6`.
///
/// # Errors
///
/// `request.too_large`, `request.invalid_json`, `document.limit_exceeded`
/// and `document.invalid` as for [`render_page`];
/// `request.too_many_documents` for more than 1,000 records;
/// `batch.no_zones`, and `batch.duplicate_zone` or `batch.unknown_zone`
/// with `item`, the zone's index in the request (a zone of another page than
/// the first zone's is unknown); `materialize.limit_exceeded` for more than
/// 100 batch pages.
pub fn plan_zone_batch_v6_json(document: &[u8], request_json: &str) -> Result<String, StudioError> {
    enforce_json_wire(&[request_json])?;
    let document = parse(document)?;
    let request: ZoneBatchRequestWire = serde_json::from_str(request_json).map_err(invalid_json)?;
    if request.record_count > WireLimits::default().max_request_documents {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "zone batch request contains too many records",
        ));
    }
    let plan = templates::plan_zone_batch(&document, request.record_count, &request.zones)
        .map_err(|error| zone_batch_error(&error))?;
    bounded_json(
        &plan,
        limits().max_output_bytes,
        ErrorCode::MaterializeLimitExceeded,
    )
}

/// `Engine.materializeZoneBatch` on a v6 document: one document per batch
/// page (`ZoneBatchMaterializeRequest`, a `MaterializeRequest` with `zones`),
/// as `mb_studio_render::template::materialize_zone_batch` fills them: JSON
/// `[document, ...]`. Until the v5 exports go, it is exported as
/// `materializeZoneBatchV6`.
///
/// # Errors
///
/// Those of [`plan_zone_batch_v6_json`] and of [`materialize_json`]'s
/// records; `materialize.limit_exceeded` for a batch page over 10,000
/// elements, documents over 128 MiB of JSON, or an id the batch makes over
/// 128 characters.
pub fn materialize_zone_batch_v6_json(
    document: &[u8],
    request_json: &str,
) -> Result<String, StudioError> {
    enforce_json_wire(&[request_json])?;
    let document = parse(document)?;
    let request: ZoneBatchMaterializeRequestWire =
        serde_json::from_str(request_json).map_err(invalid_json)?;
    let records = selected_records(&document, request.records)?;
    let pages = templates::materialize_zone_batch(
        &document,
        &records,
        &request.zones,
        templates::Options {
            locale: &request.locale,
            current_date: &request.current_date,
        },
    )
    .map_err(|error| zone_batch_error(&error))?;
    bounded_json(
        &pages,
        limits().max_output_bytes,
        ErrorCode::MaterializeLimitExceeded,
    )
}

/// `fields` (story E3-04, for E3-22): the fields the document's expressions
/// read, as `mb_studio_render::template::fields` lists them: JSON
/// `{"placeholders": [...], "inputs": [...], "derived": [{"name",
/// "expression"}]}`, mb-studio's `documentFields` and `documentInputs`.
///
/// # Errors
///
/// `request.too_large`, `request.invalid_json`, `document.limit_exceeded`
/// and `document.invalid` as for [`render_page`].
pub fn fields_json(document: &[u8]) -> Result<String, StudioError> {
    let document = parse(document)?;
    let fields = templates::fields(&document);
    bounded_json(
        &FieldsWire {
            placeholders: &fields.placeholders,
            inputs: &fields.inputs,
            derived: fields
                .derived
                .iter()
                .map(|column| DerivedWire {
                    name: &column.name,
                    expression: &column.expression,
                })
                .collect(),
        },
        limits().max_output_bytes,
        ErrorCode::MaterializeLimitExceeded,
    )
}

/// `resolveRecord` (story E3-04, for E3-22): `record_json`, a JSON object of
/// field names and values, with the document's derived columns computed, as
/// `mb_studio_render::template::resolve_record` computes them, in the locale
/// and on the date of `options_json` (`{"locale": "fr", "currentDate":
/// "2026-12-24"}`, `en` and `1970-01-01` when left out). With `"lenient":
/// true`, `resolveRecord`'s lenient mode, a column that does not evaluate
/// takes its error's text after a warning sign and the others are still
/// computed (`resolve_record_lenient`), as the canvas shows them.
///
/// # Errors
///
/// `request.too_large`, `request.invalid_json`, `document.limit_exceeded`
/// and `document.invalid` as for [`render_page`]; without `lenient`, the
/// `template.*` code of the first derived column that does not evaluate,
/// with the field of its expression, such as
/// `/data/derived/0/expression`.
pub fn resolve_record_json(
    document: &[u8],
    record_json: &str,
    options_json: &str,
) -> Result<String, StudioError> {
    enforce_json_wire(&[record_json, options_json])?;
    let document = parse(document)?;
    let record: BTreeMap<String, String> =
        serde_json::from_str(record_json).map_err(invalid_json)?;
    let options: ResolveOptionsWire = serde_json::from_str(options_json).map_err(invalid_json)?;
    let context = templates::Options {
        locale: &options.locale,
        current_date: &options.current_date,
    };
    let resolved = if options.lenient {
        templates::resolve_record_lenient(&document, &record, context)
    } else {
        templates::resolve_record(&document, &record, context)
            .map_err(|error| template_failure(&error, None))?
    };
    bounded_json(
        &resolved,
        limits().max_output_bytes,
        ErrorCode::MaterializeLimitExceeded,
    )
}
