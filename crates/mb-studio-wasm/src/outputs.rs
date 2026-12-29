// SPDX-License-Identifier: AGPL-3.0-or-later
//! The outputs of a v6 document (story E3-05): [`export_document`], which
//! `Engine.export` calls and which returns the file with its notices (story
//! E4-24), [`plan_sheet_v6_json`], `Engine.planSheet`, and
//! [`render_mono_page_v6`], the page that mb-studio's worker renders for
//! `Engine.planPrint` and plans with the printer module, whose planning
//! stays in the worker (E2-45a).
//!
//! An export reads the document as the functions of story E3-04 read it
//! (`v6.rs`), fills it with each record of the request as `materialize`
//! does, projects each page through the request's output profile in the form
//! the editor prints, and writes the projected v5 pages with the v5 code:
//! a batch PDF as `renderBatchPdf` writes one (`batch_pdf`), the PDF of a
//! `label-sheet` profile as `buildSheetPdf` writes one (`sheet::pdf`), and a
//! PNG as `renderPng` writes one. An SVG is the first export written from
//! the page's scene (story E4-29): the page is built as a scene through the
//! profile, its text laid out with the module's text engine, and written by
//! `backend::svg`. The sheet layouts and their plan are the
//! version-neutral `mb_studio_render::impose`, which reads the profile's
//! imposition (`impose::sheet_definition`).
//!
//! A raster export takes the profile's `dpi`, which the schema allows on
//! every kind, and 300 for a profile without one; a PNG may name its own
//! (`ExportRequest.dpi`). The labels of a sheet are an exception, until E4
//! and E7 settle how a design is drawn on paper: each is projected at the
//! `dpi` of the document's first `thermal` profile, which a converted v5
//! document has with its v5 `media.dpi`, and drawn on the sheet at the
//! sheet's dpi, as today's sheet export draws a v5 label of that
//! `media.dpi` at 300 dpi. A fitted QR code is snapped to the dots of that
//! `dpi` (`project::qr`), so the sheet holds the QR code today's sheet holds;
//! a document without a `thermal` profile is projected at the sheet's dpi.

use std::num::{NonZeroU16, NonZeroU32};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mb_studio_render::impose;
use mb_studio_render::model::{
    OutputProfile, OutputProfileImposition, OutputProfileKind, Sheet, Size, StudioDocument,
};
use mb_studio_render::store::ResourceStore;
use mb_studio_render::template as templates;
use mb_studio_render::v5::{Document, export, limits::WireLimits, render, sheet};

use crate::v6::{self, RecordSelectionWire};
use crate::{
    ErrorCode, ErrorDetails, MonoPage, Notice, STORE, StudioError, batch_pdf, default_current_date,
    default_locale, enforce_json_wire, enforce_sheet_wire, export_error, invalid_json, mono_page,
    render_error, sheet_error,
};

/// The dpi of a raster export through a profile without one, and of the
/// sheets of a `label-sheet` profile without one: the dpi at which the
/// editor's sheet panel exports today.
pub const DEFAULT_EXPORT_DPI: u16 = 300;

/// `ExportRequest.format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum ExportFormat {
    Pdf,
    Svg,
    Png,
    Cut,
}

/// `ExportRequest` of mb-studio's `engine/engine.ts`, with the locale and the
/// date its records are filled in, as `MaterializeRequest` has them.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ExportRequestWire {
    format: ExportFormat,
    profile: String,
    #[serde(default)]
    pages: Option<Vec<String>>,
    #[serde(default)]
    records: Option<RecordSelectionWire>,
    #[serde(default)]
    copies: Option<NonZeroU32>,
    #[serde(default)]
    dpi: Option<NonZeroU16>,
    #[serde(default)]
    first_slot: Option<u64>,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
}

/// `SheetPlanRequest`, with the dpi the sheets are drawn at.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SheetPlanRequestWire {
    item_count: u32,
    label: Size,
    imposition: OutputProfileImposition,
    #[serde(default)]
    dpi: Option<NonZeroU16>,
}

/// A refusal of a request that does not hold together: `request.invalid_json`.
fn invalid_request(text: &str) -> StudioError {
    StudioError::new(ErrorCode::RequestInvalidJson, text)
}

/// A length of the model in micrometres as the `i64` of the sheet code; one
/// past `i64::MAX`, which the schema keeps out, is held there, which the
/// plan then refuses.
fn micrometres(value: std::num::NonZeroU64) -> i64 {
    i64::try_from(value.get()).unwrap_or(i64::MAX)
}

/// A profile's dpi, which the schema holds from 72 to 2,400.
fn profile_dpi(profile: &OutputProfile) -> Option<NonZeroU16> {
    profile
        .dpi
        .and_then(|dpi| u16::try_from(dpi).ok())
        .and_then(NonZeroU16::new)
}

/// The default export dpi.
fn default_dpi() -> NonZeroU16 {
    NonZeroU16::new(DEFAULT_EXPORT_DPI).unwrap_or(NonZeroU16::MIN)
}

/// The sheet layout of an imposition, named after its kind (`grid` or
/// `explicit`), since a v6 imposition has no layout id. A preset sheet is
/// `request.invalid_json`: the module has no sheet catalogue, so the editor
/// sends the preset's grid or slots.
fn sheet_definition(
    imposition: &OutputProfileImposition,
) -> Result<impose::SheetDefinition, StudioError> {
    let id = match &imposition.sheet {
        Sheet::Grid(_) => "grid",
        Sheet::Explicit(_) => "explicit",
        Sheet::Preset { .. } => "preset",
    };
    impose::sheet_definition(imposition, id).ok_or_else(|| {
        invalid_request(
            "a preset sheet must be sent as its grid or slots: the module has no sheet presets",
        )
    })
}

/// The sheet options of an imposition: its first slot, or `first_slot` when
/// the request gives one, and `dpi`.
fn sheet_options(
    imposition: &OutputProfileImposition,
    first_slot: Option<u64>,
    dpi: NonZeroU16,
) -> sheet::SheetOptions {
    sheet::SheetOptions {
        first_slot: usize::try_from(first_slot.unwrap_or(imposition.first_slot))
            .unwrap_or(usize::MAX),
        dpi,
    }
}

/// `Engine.planSheet`: where each of `itemCount` labels of the size `label`
/// lands on the sheets of a `label-sheet` profile's imposition
/// (`SheetPlanRequest`, `{"itemCount": 5, "label": {"width": 60000,
/// "height": 22000}, "imposition": {...}}`, every length in micrometres as
/// the profile holds it, with `dpi`, the dpi the sheets are drawn at: the
/// profile's, 300 when absent). It returns the `SheetPlan` the v5
/// `planSheet` gives for the same layout (`{"pageCount", "layout": {"id",
/// "paperWidthUm", "paperHeightUm", "slots"}, "placements"}`), a grid in
/// the imposition's `fillOrder` and the first sheet from its `firstSlot`;
/// the layout's id is the sheet's kind, `grid` or `explicit`. Until the v5
/// export goes, it is exported as `planSheetV6`.
///
/// # Errors
///
/// `request.too_large` for a request over the encoded input limit;
/// `request.invalid_json` for a request that does not parse, has another
/// key, or names a preset sheet; `request.too_many_documents` for more than
/// 1,000 labels; then the `sheet.*` codes of the v5 `planSheet` for the
/// layout and the plan.
pub fn plan_sheet_v6_json(request_json: &str) -> Result<String, StudioError> {
    enforce_sheet_wire(&[request_json], 0)?;
    let request: SheetPlanRequestWire = serde_json::from_str(request_json).map_err(invalid_json)?;
    if request.item_count > WireLimits::default().max_request_documents {
        return Err(StudioError::new(
            ErrorCode::RequestTooManyDocuments,
            "sheet request contains too many items",
        ));
    }
    let definition = sheet_definition(&request.imposition)?;
    let plan = sheet::plan(
        sheet::SheetPlanInput {
            item_count: request.item_count,
            label_width_um: micrometres(request.label.width.0),
            label_height_um: micrometres(request.label.height.0),
        },
        &definition,
        sheet_options(
            &request.imposition,
            None,
            request.dpi.unwrap_or_else(default_dpi),
        ),
        &v6::limits(),
    )
    .map_err(sheet_error)?;
    // A plan always serialises; it would read as a sheet over the limits.
    serde_json::to_string(&plan)
        .map_err(|error| StudioError::new(ErrorCode::SheetLimitExceeded, error.to_string()))
}

/// A file [`export_document`] wrote (story E4-24): its bytes, and what it
/// could not keep as the document asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedFile {
    /// The file's bytes: a PDF or a PNG.
    pub bytes: Vec<u8>,
    /// What the file could not keep, each once, in the order the pages
    /// first met it: `export.font_outlined` or `export.font_unembeddable`
    /// for each family whose text is drawn as outlines. Empty today: the export writes the pages that v5
    /// prints, rasters, and embeds no font. Story E4-28 writes a PDF from
    /// the page scenes (`mb_studio_render::backend::pdf`), which returns its
    /// notices for [`Notice::from_pdf`](crate::Notice::from_pdf).
    pub notices: Vec<Notice>,
}

/// What an export writes.
enum Output {
    /// One PNG.
    Png,
    /// One SVG, from the page's scene.
    Svg,
    /// A PDF of one page per label.
    Batch,
    /// The PDF of a label sheet.
    Sheet(OutputProfileImposition),
}

/// `Engine.export`: the file `request_json` asks for (`ExportRequest`,
/// `{"format": "pdf", "profile": "thermal", "records": {"indices": [0, 1]},
/// "copies": 2}`, with `locale` and `currentDate` to fill the records, `en`
/// and `1970-01-01` when absent) of a v6 document given as the bytes of its
/// JSON.
///
/// The pages are `pages`, else the profile's, else every page of the
/// document. Without `records` the document is written as stored, each
/// `{{...}}` unsubstituted; with them, each record fills the document as
/// `materialize` fills it and repeats the pages. Each record is written
/// `copies` times (1 when absent), its pages in order each time; a
/// record's `quantityField` is the caller's to apply. Each page is
/// projected through the profile in the form the editor prints.
///
/// - `pdf` through a `label-sheet` profile writes the labels onto the
///   sheets of its imposition, from `firstSlot` (the imposition's when
///   absent) and at the profile's dpi or 300, as `buildSheetPdf` writes
///   them; the labels are projected as the module documentation says.
/// - `pdf` through any other profile writes one page per label at its
///   physical size, at the profile's dpi or 300, as `renderBatchPdf` writes
///   them.
/// - `png` writes one page of at most one record, once, at `dpi`, else the
///   profile's, else 300, as `renderPng` writes it.
/// - `svg` writes one page of at most one record, once, as the page's scene
///   through the profile (`scene::build_page`), with the profile's own dpi
///   if it has one, written by `backend::svg` (story E4-29): editable
///   vectors sized in millimetres, the text as outlines, each code with its
///   `data-mb` markers, a filled code's template expression from the
///   document as stored.
/// - `cut` is refused with `export.unsupported` until E6b.
///
/// # Errors
///
/// `request.too_large` for a request over the encoded input limit or a
/// document over 16 MiB; `request.invalid_json` for a request that does not
/// parse or has another key; `export.unsupported` for `cut`, before the
/// document is read, and for `svg` in a build without the Studio module's
/// text layout; then those of reading the document as
/// `renderPage` reads it; `request.invalid_json` for a profile the document
/// does not have, `dpi` on another format than `png`, `firstSlot` on
/// another output than a label sheet, a preset sheet, an empty `pages`, or
/// a `png` or `svg` of more than one page, record or copy; `request.too_many_documents`
/// for more than 1,000 records, or more than 100 PDF pages or 1,000 sheet
/// labels; `request.empty_batch` for no record; the `sheet.*` codes of the
/// layout and its plan; `request.too_large` where the inline resource data
/// it cannot share, times the pages it projects, is over 64 MiB; a
/// `template.*` code for the first record that does not fill, with `item`,
/// its index in the request; then the errors of `renderPage`'s projection
/// and validation for each page, with the `item` of its record where the
/// request has records, and those of the v5 batch PDF, sheet PDF or PNG;
/// for `svg`, those of the page's scene and of writing it instead
/// (`scene_error`, `svg_error`).
///
/// Each record is filled and its pages projected in turn, each label of a
/// sheet is borrowed once for all its copies, and every page shares the
/// bytes of the document's resources, its inline ones too
/// (`share_inline_resources`), so the memory an export takes does not
/// grow with the copies of a large image.
///
/// The file comes with its notices ([`ExportedFile`], story E4-24): none
/// until story E4-28 writes PDFs from the page scenes, and none for `svg`
/// until story E4-30 gives the SVG backend its own.
pub fn export_document(document: &[u8], request_json: &str) -> Result<ExportedFile, StudioError> {
    enforce_json_wire(&[request_json])?;
    let request: ExportRequestWire = serde_json::from_str(request_json).map_err(invalid_json)?;
    match request.format {
        #[cfg(not(feature = "studio"))]
        ExportFormat::Svg => {
            return Err(StudioError::new(
                ErrorCode::ExportUnsupported,
                "the svg export needs the Studio module's text layout",
            ));
        }
        ExportFormat::Cut => {
            return Err(StudioError::new(
                ErrorCode::ExportUnsupported,
                "the cut export is not written until E6b",
            ));
        }
        _ => {}
    }
    let mut document = v6::parse(document)?;
    let index = document
        .outputs
        .iter()
        .position(|profile| profile.id.as_str() == request.profile)
        .ok_or_else(|| invalid_request("the output profile is not in the document"))?;
    let profile = &document.outputs[index];
    let output = match (request.format, profile.kind, &profile.imposition) {
        (ExportFormat::Png, ..) => Output::Png,
        (ExportFormat::Svg, ..) => Output::Svg,
        (ExportFormat::Pdf, OutputProfileKind::LabelSheet, Some(imposition)) => {
            Output::Sheet(imposition.clone())
        }
        _ => Output::Batch,
    };
    if request.dpi.is_some() && !matches!(output, Output::Png) {
        return Err(invalid_request("an export dpi is for png only"));
    }
    if request.first_slot.is_some() && !matches!(output, Output::Sheet(_)) {
        return Err(invalid_request(
            "firstSlot is for the PDF of a label-sheet profile only",
        ));
    }
    let pages: Vec<String> = match request.pages {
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
    if pages.is_empty() {
        return Err(invalid_request("the export names no page"));
    }
    let own_dpi = profile_dpi(profile);
    // The dpi each page is projected at, and the sheets' dpi.
    let (dpi, sheet_dpi) = match &output {
        Output::Png => (request.dpi.or(own_dpi).unwrap_or_else(default_dpi), None),
        Output::Svg | Output::Batch => (own_dpi.unwrap_or_else(default_dpi), None),
        Output::Sheet(_) => {
            let sheet_dpi = own_dpi.unwrap_or_else(default_dpi);
            let thermal = document
                .outputs
                .iter()
                .find(|profile| profile.kind == OutputProfileKind::Thermal)
                .and_then(profile_dpi);
            (thermal.unwrap_or(sheet_dpi), Some(sheet_dpi))
        }
    };
    let records = match request.records {
        None => None,
        Some(selection) => Some(v6::selected_records(&document, selection)?),
    };
    let record_count = records.as_ref().map_or(1, Vec::len);
    let copies = request.copies.map_or(1, NonZeroU32::get);
    let labels = u64::try_from(record_count)
        .unwrap_or(u64::MAX)
        .saturating_mul(u64::from(copies))
        .saturating_mul(u64::try_from(pages.len()).unwrap_or(u64::MAX));
    if labels == 0 {
        return Err(StudioError::new(
            ErrorCode::RequestEmptyBatch,
            "export request contains no record",
        ));
    }
    let limits = v6::limits();
    match &output {
        Output::Png if labels > 1 => {
            return Err(invalid_request(
                "a png export writes one page of one record",
            ));
        }
        Output::Svg if labels > 1 => {
            return Err(invalid_request(
                "an svg export writes one page of one record",
            ));
        }
        Output::Batch if labels > u64::from(limits.max_pages) => {
            return Err(StudioError::new(
                ErrorCode::RequestTooManyDocuments,
                "export page count exceeds processing limit",
            ));
        }
        Output::Sheet(imposition) => {
            if labels > u64::from(WireLimits::default().max_request_documents) {
                return Err(StudioError::new(
                    ErrorCode::RequestTooManyDocuments,
                    "sheet export contains too many labels",
                ));
            }
            // The layout and the plan are checked before any label is
            // projected, at the size of the first page.
            let first = document
                .pages
                .iter()
                .find(|page| page.id.as_str() == pages[0])
                .ok_or_else(|| invalid_request("the export names a page the document lacks"))?;
            sheet::plan(
                sheet::SheetPlanInput {
                    item_count: u32::try_from(labels).unwrap_or(u32::MAX),
                    label_width_um: micrometres(first.size.width.0),
                    label_height_um: micrometres(first.size.height.0),
                },
                &sheet_definition(imposition)?,
                sheet_options(
                    imposition,
                    request.first_slot,
                    sheet_dpi.unwrap_or_else(default_dpi),
                ),
                &limits,
            )
            .map_err(sheet_error)?;
        }
        _ => {}
    }
    #[cfg(feature = "studio")]
    if matches!(output, Output::Svg) {
        let record = records.and_then(|records| records.into_iter().next());
        let fill = templates::Options {
            locale: &request.locale,
            current_date: &request.current_date,
        };
        // The SVG backend's notices are story E4-30's.
        return svg_page(&document, &pages[0], index, record.as_ref(), fill).map(|bytes| {
            ExportedFile {
                bytes,
                notices: Vec::new(),
            }
        });
    }
    // The projection takes the profile's dpi over its own: without one, each
    // page is projected at `dpi`.
    document.outputs[index].dpi = None;
    // Each page projected shares the bytes of the document's resources,
    // its inline ones too, and each record is filled and projected in turn,
    // its filled document dropped before the next.
    let (store, unshared) = share_inline_resources(&mut document);
    let projections = record_count.saturating_mul(pages.len());
    if unshared.saturating_mul(projections) > COPIED_RESOURCE_BYTES {
        return Err(StudioError::new(
            ErrorCode::RequestTooLarge,
            "export copies more resource data than it may",
        ));
    }
    let mut projected = Vec::with_capacity(projections);
    let mut project = |filled: &StudioDocument, item: Option<usize>| {
        for page in &pages {
            let page = v6::projected_in(
                &store,
                filled,
                page,
                &request.profile,
                Some(dpi.get()),
                true,
                &limits,
            )
            .map_err(|error| at_item(error, item))?;
            projected.push(page);
        }
        Ok::<_, StudioError>(())
    };
    match records {
        None => project(&document, None)?,
        Some(records) => {
            let options = templates::Options {
                locale: &request.locale,
                current_date: &request.current_date,
            };
            for (item, record) in records.iter().enumerate() {
                let filled = templates::materialize(&document, record, options)
                    .map_err(|error| v6::template_failure(&error, Some(item)))?;
                project(&filled.document, Some(item))?;
            }
        }
    }
    // Each record's pages, `copies` times, record after record, each label
    // borrowed once for all its copies.
    let labels: Vec<&Document> = projected
        .chunks(pages.len())
        .flat_map(|record| (0..copies).flat_map(move |_| record.iter()))
        .collect();
    let bytes = match output {
        // Written from the page's scene above.
        Output::Svg => Err(StudioError::new(
            ErrorCode::ExportUnsupported,
            "the svg export needs the Studio module's text layout",
        )),
        Output::Png => {
            let page = labels[0];
            let raster =
                render::render_with_limits(page, render::options_for_document(page), &limits)
                    .map_err(render_error)?;
            export::png_with_limits(&raster, page.media.dpi, &limits).map_err(export_error)
        }
        Output::Batch => batch_pdf(&labels, &limits),
        Output::Sheet(imposition) => sheet::pdf_within_limits(
            &labels,
            &sheet_definition(&imposition)?,
            sheet_options(
                &imposition,
                request.first_slot,
                sheet_dpi.unwrap_or_else(default_dpi),
            ),
            &limits,
        )
        .map_err(sheet_error),
    }?;
    Ok(ExportedFile {
        bytes,
        notices: Vec::new(),
    })
}

/// The SVG of the page whose id is `page` of `document`, filled with
/// `record` if there is one, through its profile at `profile`: the page's
/// scene (`scene::build_page`), its text laid out with the module's text
/// engine and its resources read from the module's store, then the
/// document's `dataBase64`, written by `backend::svg` with each code's
/// template expression from the page as `document` holds it.
#[cfg(feature = "studio")]
fn svg_page(
    document: &StudioDocument,
    page: &str,
    profile: usize,
    record: Option<&std::collections::BTreeMap<String, String>>,
    fill: templates::Options<'_>,
) -> Result<Vec<u8>, StudioError> {
    use mb_studio_render::backend::svg::{SvgSources, write_svg};
    use mb_studio_render::scene::{SceneOptions, build_page};

    let filled = match record {
        None => None,
        Some(record) => {
            let filled = templates::materialize(document, record, fill)
                .map_err(|error| v6::template_failure(&error, None))?;
            Some(filled.document)
        }
    };
    let drawn = filled.as_ref().unwrap_or(document);
    let template = document
        .pages
        .iter()
        .find(|candidate| candidate.id.as_str() == page);
    STORE.with(|store| {
        let store = store.borrow();
        crate::text::with_engine(|engine| {
            let options = SceneOptions {
                dpi: None,
                store: Some(&store),
                text: Some(engine),
            };
            let scene = build_page(drawn, page, &drawn.outputs[profile], &options)
                .map_err(|error| scene_error(&error, drawn))?;
            let engine = engine.borrow();
            let sources = SvgSources {
                document: drawn,
                store: Some(&store),
                text: Some(&engine),
                template,
            };
            write_svg(&scene, &sources)
                .map(String::into_bytes)
                .map_err(|error| svg_error(&error, drawn, scene_page(drawn, page)))
        })
    })
}

/// The index of the page whose id is `page`, which the scene found.
#[cfg(feature = "studio")]
fn scene_page(document: &StudioDocument, page: &str) -> Option<usize> {
    document
        .pages
        .iter()
        .position(|candidate| candidate.id.as_str() == page)
}

/// The pointer of an element, or of the data of the resource an image or a
/// placed SVG element names.
#[cfg(feature = "studio")]
fn element_pointer(
    document: &StudioDocument,
    page: Option<usize>,
    element: Option<usize>,
    data: bool,
) -> Option<String> {
    let (page, element) = (page?, element?);
    let resource = data
        .then(|| match document.pages.get(page)?.elements.get(element)? {
            mb_studio_render::model::Element::Image { resource, .. }
            | mb_studio_render::model::Element::Svg { resource, .. } => document
                .resources
                .iter()
                .position(|candidate| candidate.sha256 == *resource)
                .map(|index| format!("/resources/{index}/dataBase64")),
            _ => None,
        })
        .flatten();
    resource.or_else(|| Some(format!("/pages/{page}/elements/{element}")))
}

/// A page's scene that cannot be built, for the SVG export, with the codes
/// of the projection's refusals (`renderPage`): `request.invalid_json` for
/// a page or profile the document lacks; `resource.missing` for an image's
/// or a placed SVG's bytes that neither the store nor the document holds,
/// at its data; `render.resource` for one that cannot be read;
/// `render.too_large` for an image over 25 megapixels, a value past the
/// scene's range, or a page past its limits; `render.barcode`, `render.qr`
/// and `render.qr_too_small`, with its `dots`, for a code; the layout's
/// code for a text frame that does not lay out (`measureText`'s);
/// `render.unsupported` for an element the scene does not draw yet; and
/// `document.invalid` for a reference to nothing or printable bounds
/// outside the page, which validation refuses first. Each but the first
/// has the element's pointer where the scene names one.
#[cfg(feature = "studio")]
fn scene_error(
    error: &mb_studio_render::scene::SceneError,
    document: &StudioDocument,
) -> StudioError {
    use mb_studio_render::scene::SceneErrorCode;

    let at = |data: bool| element_pointer(document, error.page, error.element, data);
    let (code, field) = match error.code {
        SceneErrorCode::UnknownPage | SceneErrorCode::UnknownProfile => {
            (ErrorCode::RequestInvalidJson, None)
        }
        SceneErrorCode::ResourceMissing => (ErrorCode::ResourceMissing, at(true)),
        SceneErrorCode::Resource => (ErrorCode::RenderResource, at(false)),
        SceneErrorCode::ImageTooLarge | SceneErrorCode::OutOfRange | SceneErrorCode::Limit => {
            (ErrorCode::RenderTooLarge, at(false))
        }
        SceneErrorCode::Barcode => (ErrorCode::RenderBarcode, at(false)),
        SceneErrorCode::Qr => (ErrorCode::RenderQr, at(false)),
        SceneErrorCode::QrTooSmall => (ErrorCode::RenderQrTooSmall, at(false)),
        SceneErrorCode::TextPending => (ErrorCode::RenderUnsupported, at(false)),
        SceneErrorCode::Layout(layout) => (crate::text::layout_code(layout.code), at(false)),
        _ => (ErrorCode::DocumentInvalid, at(false)),
    };
    StudioError::new(code, error.to_string()).with_details(ErrorDetails {
        field,
        dots: error.dots,
        ..ErrorDetails::default()
    })
}

/// A page's SVG that cannot be written: `resource.missing` for an image's
/// or a face's bytes that neither the store, the document nor the text
/// engine holds, at its data; `render.resource` for one that is not a PNG
/// or a JPEG or cannot be read; `render.too_large` for a page that is no
/// size, which the scene never builds.
#[cfg(feature = "studio")]
fn svg_error(
    error: &mb_studio_render::backend::svg::SvgError,
    document: &StudioDocument,
    page: Option<usize>,
) -> StudioError {
    use mb_studio_render::backend::svg::SvgErrorCode;

    let at = |data: bool| element_pointer(document, page, error.element, data);
    let (code, field) = match error.code {
        SvgErrorCode::ResourceMissing => (ErrorCode::ResourceMissing, at(true)),
        SvgErrorCode::Resource => (ErrorCode::RenderResource, at(false)),
        _ => (ErrorCode::RenderTooLarge, None),
    };
    StudioError::new(code, error.to_string()).with_details(ErrorDetails {
        field,
        ..ErrorDetails::default()
    })
}

/// The most bytes of resource data an export copies into the pages it
/// projects: the base64 of the inline resources it cannot share, a data
/// that is not the canonical base64 of bytes with the resource's SHA-256,
/// times the pages it projects (records times pages). Over it, the export
/// is refused with `request.too_large` before any record is filled, where
/// it would copy the data into every page and run out of memory.
const COPIED_RESOURCE_BYTES: usize = 64 * 1024 * 1024;

/// Puts each inline resource of `document` whose `dataBase64` is the
/// canonical base64 of bytes with its SHA-256 into a copy of the module's
/// store, and leaves its `dataBase64` out of the document, so that every
/// record filled and every page projected shares its bytes, as they share
/// those of a resource from the store, instead of copying its data. The
/// copy has no ceiling, and the module's store is left as it was. Returns
/// the copy and the bytes of base64 left in the document, of the resources
/// it cannot share, which are read as before. Bytes the copy holds already
/// are not stored twice.
fn share_inline_resources(document: &mut StudioDocument) -> (ResourceStore, usize) {
    let mut store = STORE.with(|store| store.borrow().clone_with_ceiling(usize::MAX));
    let mut unshared = 0usize;
    for resource in &mut document.resources {
        let Some(data) = resource
            .data_base64
            .as_deref()
            .filter(|data| !data.is_empty())
        else {
            continue;
        };
        let shared = STANDARD.decode(data).is_ok_and(|bytes| {
            store
                .put(
                    resource.sha256.as_str(),
                    &resource.media_type.to_string(),
                    bytes,
                )
                .is_ok()
        });
        if shared {
            resource.data_base64 = None;
        } else {
            unshared = unshared.saturating_add(data.len());
        }
    }
    (store, unshared)
}

/// `error` with `item`, the index of the record in the request, where it
/// has none: a page of a record that does not project or validate.
fn at_item(error: StudioError, item: Option<usize>) -> StudioError {
    match item {
        Some(item) if error.details().item.is_none() => {
            let details = ErrorDetails {
                item: u32::try_from(item).ok(),
                ..error.details().clone()
            };
            error.with_details(details)
        }
        _ => error,
    }
}

/// `renderMonoPageV6` (story E3-05), the page that `Engine.planPrint` plans:
/// the page whose id is `page` of a v6 document, filled, projected and drawn
/// as [`render_page`](crate::render_page) draws it (`options_json` is
/// `RenderOptions`), as the [`MonoPage`] that
/// [`render_mono_page`](crate::render_mono_page) returns for a v5 document
/// and the printer module's `plan` takes: the dots packed eight to a byte,
/// with the page's dpi and media. The worker plans these pages with the
/// printer module as it plans the pages of `renderMonoPage` today (E2-45a).
/// Until the v5 export goes, it is exported under this name.
///
/// # Errors
///
/// Those of [`render_page`](crate::render_page) but the limit of an RGBA
/// page.
pub fn render_mono_page_v6(
    document: &[u8],
    page: &str,
    options_json: &str,
) -> Result<MonoPage, StudioError> {
    let limits = v6::limits();
    let projected = v6::render_projection(document, page, options_json, &limits)?;
    mono_page(&projected, &limits)
}
