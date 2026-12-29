// SPDX-License-Identifier: AGPL-3.0-or-later
//! `measureText` (story E4-14): one text frame laid out with
//! `mb_studio_render::layout`, synchronously, for the canvas on the page's
//! inline host, as `docs/engine-api.md` ("Synchronous calls on the inline
//! host") defines it after mb-studio's story E2-41.
//!
//! The request is the JSON of mb-studio's `TextFrameRequest`: the frame, its
//! story and the fonts the story names, never the document, which would
//! take the keystroke's budget to read. Its parts are checked against their
//! definitions in the v6 schema, the story against the rules `validate`
//! checks on a story alone, and the references inside the request; the
//! story is filled with the record, if there is one, as `materialize` fills
//! it; and the frame is laid out with the module's text engine, whose faces
//! and paragraph cache outlive the call, so that a keystroke lays out the
//! one paragraph it changes. The fonts' bytes come from the module's store
//! (`putResource`), never from the request.
//!
//! The result is [`MeasuredText`]: the JSON of `TextMetrics`; with the
//! editor's table, the table's clusters beside it as numbers, which the
//! module hands the page as one `Float64Array` (decision 23 of the E4
//! stories); and for a story in the bitmap face, its pieces' cells beside it
//! as bytes, which the module hands the page as one `Uint8Array`; so that no
//! keystroke writes or parses either as JSON.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

use mb_studio_render::layout::{
    self, FontSources, FrameContext, FrameLayout, Hyphen, LayoutError, LayoutErrorCode,
    TableCluster, TableLine, TextEngine, TextFrame, TextLine, TextPiece, TextRange,
};
use mb_studio_render::model::{self, Element, Font, ModelError, Story};
use mb_studio_render::template::{self as templates, DerivedColumn, MaterializeError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    ErrorCode, ErrorDetails, STORE, StudioError, default_current_date, default_locale,
    enforce_json_wire, invalid_json, template_code,
};

thread_local! {
    /// The module's text engine: its faces, by the SHA-256 of their
    /// resource, and its cache of paragraph layouts. A WebAssembly instance
    /// runs one thread, so it is the instance's engine, as [`STORE`] is its
    /// store; natively each thread has its own.
    static ENGINE: RefCell<TextEngine> = RefCell::new(TextEngine::new());
}

/// The members of a request: `TextFrameRequest`, with the fixed `scale` of
/// the editor's fallback for a shrink-to-fit frame (story E4-10) and the
/// `table` option of the editor's table (task 6).
const MEMBERS: [&str; 11] = [
    "frame",
    "story",
    "fonts",
    "path",
    "dpi",
    "record",
    "derived",
    "locale",
    "currentDate",
    "scale",
    "table",
];

/// The members a request must have.
const REQUIRED: [&str; 3] = ["frame", "story", "fonts"];

/// Each member of a request that is a part of a v6 document, with the
/// subschema of `studio-v6.schema.json` it is checked against, in the order
/// they are checked.
const PARTS: [(&str, &str); 6] = [
    ("frame", "/$defs/textFrame"),
    ("story", "/$defs/story"),
    ("fonts", "/properties/fonts"),
    ("path", "/$defs/path"),
    ("derived", "/$defs/data/properties/derived"),
    // The dpi of the output profile the canvas shows.
    ("dpi", "/$defs/outputProfile/properties/dpi"),
];

/// Where a refusal of the layout is reported: the field of the font or run
/// it names, or of the request's scale or dpi.
#[derive(Debug, Clone, Copy)]
enum At {
    /// The source of the font at fault: `/fonts/<i>/source/resource`, or
    /// `/fonts/<i>/source/builtin` for the bitmap face.
    FontSource,
    /// The font of the run at fault, or of the story's defaults.
    RunFont,
    /// The story's runs.
    Runs,
    /// The request's `scale`.
    Scale,
    /// The request's `dpi`.
    Dpi,
}

/// How [`measure_text`] reports each refusal of the layout: the wire
/// code and the field. The first five a valid request can reach; the other
/// four its own checks refuse first, as `validate` refuses such a document
/// (story E4-09), and as a `builtin` font without the request's `dpi` is
/// refused before the layout (story E2-41), so they are `document.invalid`
/// should they come. A code not listed, such as one a later layout adds, is
/// `document.invalid` without a field.
const LAYOUT_ERRORS: [(LayoutErrorCode, ErrorCode, At); 9] = [
    (
        LayoutErrorCode::ResourceMissing,
        ErrorCode::ResourceMissing,
        At::FontSource,
    ),
    (
        LayoutErrorCode::FontUnreadable,
        ErrorCode::LayoutFontUnreadable,
        At::FontSource,
    ),
    (
        LayoutErrorCode::FontTooLarge,
        ErrorCode::LayoutFontTooLarge,
        At::FontSource,
    ),
    (
        LayoutErrorCode::OutOfRange,
        ErrorCode::LayoutOutOfRange,
        At::Scale,
    ),
    (
        LayoutErrorCode::BitmapPending,
        ErrorCode::LayoutBitmapPending,
        At::FontSource,
    ),
    (
        LayoutErrorCode::UnknownFont,
        ErrorCode::DocumentInvalid,
        At::RunFont,
    ),
    (
        LayoutErrorCode::StoryRuns,
        ErrorCode::DocumentInvalid,
        At::Runs,
    ),
    (
        LayoutErrorCode::ResourceHashMismatch,
        ErrorCode::DocumentInvalid,
        At::FontSource,
    ),
    (
        LayoutErrorCode::BitmapNoDpi,
        ErrorCode::DocumentInvalid,
        At::Dpi,
    ),
];

/// A derived column of the request's `derived`, the document's
/// `data.derived`.
#[derive(Deserialize)]
struct Derived {
    name: String,
    expression: String,
}

/// What the request gives the templates: the record whose values the canvas
/// shows, and the locale and date, which default as `evaluate`'s do.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Filling {
    #[serde(default)]
    record: Option<BTreeMap<String, String>>,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_current_date")]
    current_date: String,
    #[serde(default)]
    scale: Option<i64>,
    #[serde(default)]
    table: bool,
}

/// The result: mb-studio's `TextMetrics`, each line with its pieces, the
/// story laid out when the request has a record, and the editor's table
/// when the request asks for it.
#[derive(Serialize)]
struct MetricsWire<'a> {
    lines: Vec<LineWire>,
    height: f32,
    overflows: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    story: Option<&'a Story>,
    #[serde(skip_serializing_if = "Option::is_none")]
    table: Option<TableWire>,
}

/// The editor's table (story E4-14 task 6) as the JSON holds it: the kept
/// lines, and how many paragraphs the call laid out and took from the cache.
/// Its clusters cross beside the JSON ([`MeasuredText::clusters`]).
#[derive(Serialize)]
struct TableWire {
    lines: Vec<TableLineWire>,
    layouts: u64,
    cached: u64,
}

#[derive(Serialize)]
struct TableLineWire {
    start: u32,
    end: u32,
    top: f32,
    height: f32,
    baseline: f32,
    x: f32,
    width: f32,
    paragraph: usize,
}

impl TableLineWire {
    fn of(line: &TableLine) -> Self {
        let (start, end) = utf16(line.text);
        Self {
            start,
            end,
            top: line.top,
            height: line.height,
            baseline: line.baseline,
            x: line.x,
            width: line.width,
            paragraph: line.paragraph,
        }
    }
}

/// How many numbers [`MeasuredText::clusters`] holds for each cluster of the
/// editor's table: its UTF-16 start and end, the index of its line, its x
/// and advance, and its flags, in that order.
pub const TABLE_CLUSTER_STRIDE: usize = 6;

/// How many bytes [`MeasuredText::cells`] holds for each cell: its eight
/// rows.
pub const BITMAP_CELL_BYTES: usize = 8;

/// What `measureText` returns (story E4-14, decisions 19 and 23 of the E4
/// stories): the frame's `TextMetrics` as JSON; when the request asks for
/// the editor's table, the table's clusters beside it as numbers; and when
/// a piece is in the bitmap face, the pieces' cells beside it as bytes. The
/// Studio module returns them as an object `{ metrics, clusters, cells }`,
/// `clusters` a `Float64Array` present only with the table and `cells` a
/// `Uint8Array` present only with a piece in the bitmap face.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasuredText {
    /// The JSON of `TextMetrics`. With `table: true`, its `table` holds the
    /// table's lines, `layouts` and `cached`, and no clusters.
    pub metrics: String,
    /// Only with `table: true`: the table's clusters in the table's order,
    /// line by line and each line's in visual order (left to right),
    /// [`TABLE_CLUSTER_STRIDE`] numbers a cluster: its UTF-16 start and end,
    /// the index of its line, its x and its advance, the layout's `f32`
    /// micrometres, and its flags, the bits of `layout::ClusterFlags` (1
    /// right to left, 2 space, 4 word start, 8 soft wrap, 16 ligature
    /// continuation, 32 missing, 64 control). Every value is exact in an
    /// `f64`.
    pub clusters: Option<Vec<f64>>,
    /// Only when a piece is in the bitmap face: the cells of the pieces in
    /// the bitmap face, in the order of the metrics' lines and of each
    /// line's pieces, each piece's left to right, [`BITMAP_CELL_BYTES`]
    /// bytes a cell, its rows top first, the least significant bit of each
    /// leftmost (`layout::BitmapPiece::cells`). A character outside ASCII,
    /// which the face lacks, is a cell of zeros, in a piece the metrics mark
    /// `missing`. Each such piece's `bitmap` gives the index of its first
    /// cell, `first`, and how many it has, `count`.
    pub cells: Option<Vec<u8>>,
}

/// The clusters of the editor's table as [`MeasuredText::clusters`] holds
/// them, copied once from the table.
fn cluster_numbers(clusters: &[TableCluster]) -> Vec<f64> {
    let mut numbers = Vec::with_capacity(clusters.len() * TABLE_CLUSTER_STRIDE);
    for cluster in clusters {
        let (start, end) = utf16(cluster.text);
        numbers.extend([
            f64::from(start),
            f64::from(end),
            // A line index is far below 2^53.
            cluster.line as f64,
            f64::from(cluster.x),
            f64::from(cluster.advance),
            f64::from(cluster.flags.bits()),
        ]);
    }
    numbers
}

#[derive(Serialize)]
struct LineWire {
    start: u32,
    end: u32,
    baseline: f32,
    width: f32,
    pieces: Vec<PieceWire>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PieceWire {
    start: u32,
    end: u32,
    x: f32,
    width: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<usize>,
    word_spacing: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    hyphen: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    missing: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    control: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    bitmap: Option<BitmapWire>,
}

/// What a piece in the bitmap face draws its cells with
/// (`layout::BitmapPiece`, story E4-14 and decision 19 of the E4 stories):
/// `{"dot", "scale", "advance", "slant", "underline", "x", "baseline",
/// "first", "count"}`, `underline` only for an underlined run, `x` and
/// `baseline` in whole dots, and the piece's cells the `count` cells of
/// [`MeasuredText::cells`] from cell `first` on.
#[derive(Serialize)]
struct BitmapWire {
    dot: f64,
    scale: u32,
    advance: i64,
    slant: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    underline: Option<u32>,
    x: i64,
    baseline: i64,
    first: usize,
    count: usize,
}

impl LineWire {
    /// `line` on the wire, the cells of its pieces in the bitmap face added
    /// to `cells`.
    fn of(line: &TextLine, cells: &mut Vec<u8>) -> Self {
        let (start, end) = utf16(line.text);
        Self {
            start,
            end,
            baseline: line.baseline,
            width: line.width,
            pieces: line
                .pieces
                .iter()
                .map(|piece| PieceWire::of(piece, cells))
                .collect(),
        }
    }
}

impl PieceWire {
    /// `piece` on the wire, its cells, if it is in the bitmap face, added to
    /// `cells`.
    fn of(piece: &TextPiece, cells: &mut Vec<u8>) -> Self {
        let (start, end) = utf16(piece.text);
        Self {
            start,
            end,
            x: piece.x,
            width: piece.width,
            run: piece.run,
            word_spacing: piece.word_spacing,
            hyphen: piece.hyphen.map(|hyphen| match hyphen {
                Hyphen::Hyphen => "\u{2010}",
                Hyphen::HyphenMinus => "-",
                Hyphen::None => "",
            }),
            missing: piece.missing,
            control: piece.control,
            bitmap: piece.bitmap.as_ref().map(|bitmap| {
                let first = cells.len() / BITMAP_CELL_BYTES;
                for cell in &bitmap.cells {
                    cells.extend(cell.unwrap_or_default());
                }
                BitmapWire {
                    dot: bitmap.dot,
                    scale: bitmap.scale,
                    advance: bitmap.advance,
                    slant: bitmap.slant,
                    underline: bitmap.underline,
                    x: bitmap.x,
                    baseline: bitmap.baseline,
                    first,
                    count: bitmap.cells.len(),
                }
            }),
        }
    }
}

fn utf16(range: TextRange) -> (u32, u32) {
    (range.start.utf16, range.end.utf16)
}

/// `Engine.measureText` (story E4-14): the `TextMetrics` of the text frame
/// of `request_json`, mb-studio's `TextFrameRequest`, as [`MeasuredText`].
/// Its `metrics` are the JSON `{"lines": [{"start", "end", "baseline",
/// "width", "pieces": [{"start", "end", "x", "width", "run", "wordSpacing",
/// "hyphen", "missing", "control", "bitmap"}]}], "height", "overflows",
/// "scale", "story", "table": {"lines", "layouts", "cached"}}`. Offsets are
/// UTF-16 code units of the story laid out; lengths are the layout's `f32`
/// micrometres, from the content box's top left corner, each written as the
/// shortest decimal that reads back as it. `run` is absent when the story
/// has no runs; `hyphen` (`"\u2010"`, `"-"` or `""`) is on the piece that
/// ends at the soft hyphen its line wraps at; `missing` is present and true
/// on a piece its run's face has no glyphs for, and `control` on a piece of
/// control characters; `bitmap` is on a piece in the bitmap face, what its
/// cells are drawn with, its cells in [`MeasuredText::cells`]
/// (`layout::BitmapPiece`: `{"dot", "scale", "advance", "slant",
/// "underline", "x", "baseline", "first", "count"}`); `scale` is on a
/// shrink-to-fit frame; `story`, the story filled with the record, is there
/// when the request has a `record`; and `table`, with `table: true`, is the
/// editor's table without its clusters, which [`MeasuredText::clusters`]
/// holds. `docs/engine-api.md` describes the request.
///
/// # Errors
///
/// `request.too_large` over the encoded input limit; `request.invalid_json`
/// for text that is not I-JSON, is not an object, lacks `frame`, `story` or
/// `fonts`, has another member, or whose `record`, `locale`,
/// `currentDate` or `scale` has the wrong type; `document.invalid`, with
/// `details.field` a pointer into the request, for a part that fails its
/// schema definition, a story that breaks rule 4 or has threaded frames,
/// and a reference that does not resolve; the `template.*` codes for the
/// story's expressions, at `/story/text`, and its record's derived columns,
/// at `/derived/<i>/expression`; and the layout's refusals, as
/// `LAYOUT_ERRORS` maps them: `resource.missing`, `layout.font_unreadable` and
/// `layout.font_too_large` at `/fonts/<i>/source/resource`,
/// `layout.bitmap_pending` at `/fonts/<i>/source/builtin` for a story that
/// mixes the bitmap face with an outline face (story E4-51), and
/// `layout.out_of_range` at `/scale`.
pub fn measure_text(request_json: &str) -> Result<MeasuredText, StudioError> {
    enforce_json_wire(&[request_json])?;
    let request = model::parse_document_json(request_json.as_bytes())
        .map_err(|error| StudioError::new(ErrorCode::RequestInvalidJson, error.message))?;
    let Value::Object(mut request) = request else {
        return Err(invalid_request("the request is not an object"));
    };
    if request.keys().any(|key| !MEMBERS.contains(&key.as_str())) {
        return Err(invalid_request("the request has an unknown member"));
    }
    if REQUIRED.iter().any(|key| !request.contains_key(*key)) {
        return Err(invalid_request("the request lacks a member"));
    }
    for (member, definition) in PARTS {
        if let Some(value) = request.get(member)
            && let Some(error) = model::check_definition(definition, value).first()
        {
            return Err(schema_error(member, error));
        }
    }
    let part = |request: &mut Map<String, Value>, member: &str| request.remove(member);
    let frame: Element = typed(part(&mut request, "frame"))?;
    let story: Story = typed(part(&mut request, "story"))?;
    let fonts: Vec<Font> = typed(part(&mut request, "fonts"))?;
    let path: Option<Element> = typed(part(&mut request, "path"))?;
    let derived: Option<Vec<Derived>> = typed(part(&mut request, "derived"))?;
    let dpi = request.remove("dpi");
    // The schema never allows `null` for an optional member, and neither
    // does the request.
    if request.values().any(Value::is_null) {
        return Err(invalid_request("a member of the request is null"));
    }
    let filling: Filling = serde_json::from_value(Value::Object(request)).map_err(invalid_json)?;

    if let Some(error) = model::check_story(&story).first() {
        return Err(document_invalid(
            error.to_string(),
            format!(
                "/story{}",
                error.details.field.as_deref().unwrap_or_default()
            ),
        ));
    }
    check_references(&frame, &story, &fonts, path.as_ref(), dpi.is_some())?;
    let frame_box = TextFrame::of(&frame)
        .ok_or_else(|| document_invalid("the frame is not a text frame", "/frame/type"))?;

    let filled = match &filling.record {
        None => {
            templates::check_expressions(&story.text).map_err(|error| {
                let text = match &error {
                    templates::TemplateError::Transform(_) => "unknown transform".to_owned(),
                    other => other.to_string(),
                };
                template_failure(&error, text, Some("/story/text".to_owned()))
            })?;
            None
        }
        Some(record) => {
            let options = templates::Options {
                locale: &filling.locale,
                current_date: &filling.current_date,
            };
            let columns: Vec<DerivedColumn> = derived
                .into_iter()
                .flatten()
                .map(|column| DerivedColumn {
                    name: column.name,
                    expression: column.expression,
                })
                .collect();
            let resolved =
                templates::resolve_derived(&columns, record, options).map_err(|error| {
                    let field = match &error {
                        MaterializeError::Derived { index, .. } => {
                            Some(format!("/derived/{index}/expression"))
                        }
                        MaterializeError::Element { .. } => None,
                    };
                    template_failure(error.template_error(), error.to_string(), field)
                })?;
            Some(
                templates::fill_story(&story, &resolved, options).map_err(|error| {
                    template_failure(&error, error.to_string(), Some("/story/text".to_owned()))
                })?,
            )
        }
    };
    let laid_out = filled.as_ref().unwrap_or(&story);
    // A scale outside 1 to 1000, or outside what `u16` holds, is out of
    // range for a shrink-to-fit frame; any other frame ignores it.
    let scale = filling.scale.map(|scale| u16::try_from(scale).unwrap_or(0));
    // The schema holds the dpi to 72 to 2400, which `u16` holds; the bitmap
    // face is laid out at it (story E4-11).
    let dpi = dpi
        .as_ref()
        .and_then(Value::as_u64)
        .and_then(|dpi| u16::try_from(dpi).ok());
    let (frame_layout, counters) = lay_out(&frame_box, laid_out, &fonts, scale, dpi)
        .map_err(|error| layout_failure(&error, laid_out, &fonts))?;
    let metrics = frame_layout.metrics();
    let (table, clusters) = filling
        .table
        .then(|| {
            let table = frame_layout.table();
            let wire = TableWire {
                lines: table.lines.iter().map(TableLineWire::of).collect(),
                layouts: counters.layouts,
                cached: counters.hits,
            };
            (wire, cluster_numbers(&table.clusters))
        })
        .unzip();
    let mut cells = Vec::new();
    let wire = MetricsWire {
        lines: metrics
            .lines
            .iter()
            .map(|line| LineWire::of(line, &mut cells))
            .collect(),
        height: metrics.height,
        overflows: metrics.overflows,
        scale: metrics.scale,
        story: filled.as_ref(),
        table,
    };
    // The result's types always serialise: strings, numbers and booleans.
    let metrics = serde_json::to_string(&wire).map_err(invalid_json)?;
    let in_bitmap_face = wire
        .lines
        .iter()
        .flat_map(|line| &line.pieces)
        .any(|piece| piece.bitmap.is_some());
    Ok(MeasuredText {
        metrics,
        clusters,
        cells: in_bitmap_face.then_some(cells),
    })
}

/// `frame` laid out with `story` and `fonts` by the module's engine, the
/// fonts' bytes read from the module's store, a story in the bitmap face at
/// `dpi`, with how many paragraphs the layout laid out and took from the
/// engine's cache.
fn lay_out(
    frame: &TextFrame,
    story: &Story,
    fonts: &[Font],
    scale: Option<u16>,
    dpi: Option<u16>,
) -> Result<(FrameLayout, layout::LayoutCounters), LayoutError> {
    STORE.with(|store| {
        let store = store.borrow();
        ENGINE.with(|engine| {
            let mut engine = engine.borrow_mut();
            let before = engine.counters();
            let mut context = FrameContext {
                engine: &mut engine,
                sources: FontSources {
                    store: Some(&store),
                    resources: &[],
                },
                scale,
                dpi,
            };
            let laid = layout::layout_frame(frame, story, fonts, &mut context)?;
            let after = engine.counters();
            Ok((
                laid,
                layout::LayoutCounters {
                    layouts: after.layouts - before.layouts,
                    hits: after.hits - before.hits,
                },
            ))
        })
    })
}

/// `f` with the module's text engine, which the SVG export lays a page's
/// text frames out with and draws their glyphs from (story E4-29).
pub(crate) fn with_engine<R>(f: impl FnOnce(&RefCell<TextEngine>) -> R) -> R {
    ENGINE.with(f)
}

/// The wire code of a refusal of the layout, as [`LAYOUT_ERRORS`] maps it,
/// for a page's text frame that the SVG export lays out (story E4-29):
/// `document.invalid` for a code without its row.
pub(crate) fn layout_code(code: LayoutErrorCode) -> ErrorCode {
    LAYOUT_ERRORS
        .iter()
        .find(|(layout_code, _, _)| *layout_code == code)
        .map_or(ErrorCode::DocumentInvalid, |&(_, code, _)| code)
}

/// Drops from the module's engine each face whose resource the module's
/// store no longer holds (`retainResources`, story E2-47): the engine's
/// faces are copies of the store's bytes, outside its ceiling.
pub(crate) fn retain_faces() {
    STORE.with(|store| {
        let store = store.borrow();
        ENGINE.with(|engine| {
            engine
                .borrow_mut()
                .retain_faces(|sha256| store.contains(sha256));
        });
    });
}

/// How many faces the module's text engine holds, and how many families its
/// font collection registers, one a face: what `retainResources` drops with
/// the resources (story E4-14). For tests.
#[doc(hidden)]
#[must_use]
pub fn text_engine_faces() -> (usize, usize) {
    ENGINE.with(|engine| {
        let mut engine = engine.borrow_mut();
        (engine.faces(), engine.registered_families())
    })
}

/// A part of the request read with the model types, which a part that
/// passed its schema definition always is.
fn typed<T: serde::de::DeserializeOwned>(value: Option<Value>) -> Result<T, StudioError> {
    serde_json::from_value(value.unwrap_or(Value::Null)).map_err(invalid_json)
}

/// The references inside the request, as rules 1 and 2 of `validate` check
/// a document's: the frame shows the story, every font the story names is
/// in `fonts` once, the frame's path is the request's `path`, and a request
/// with a `builtin` font has a `dpi`.
fn check_references(
    frame: &Element,
    story: &Story,
    fonts: &[Font],
    path: Option<&Element>,
    dpi: bool,
) -> Result<(), StudioError> {
    let Element::Text {
        story: shown,
        path: on_path,
        ..
    } = frame
    else {
        return Err(document_invalid(
            "the frame is not a text frame",
            "/frame/type",
        ));
    };
    if shown.as_str() != story.id.as_str() {
        return Err(document_invalid(
            "the frame does not show the story",
            "/frame/story",
        ));
    }
    let mut known = HashSet::with_capacity(fonts.len());
    for (index, font) in fonts.iter().enumerate() {
        if !known.insert(font.id.as_str()) {
            return Err(document_invalid(
                "a font is given twice",
                format!("/fonts/{index}/id"),
            ));
        }
    }
    let known = |id: &str| known.contains(id);
    if !known(story.defaults.font.as_str()) {
        return Err(document_invalid(
            "the story names a font the request does not give",
            "/story/defaults/font",
        ));
    }
    for (index, run) in story.runs.iter().enumerate() {
        if run.font.as_ref().is_some_and(|font| !known(font.as_str())) {
            return Err(document_invalid(
                "the story names a font the request does not give",
                format!("/story/runs/{index}/font"),
            ));
        }
    }
    if let Some(on_path) = on_path {
        let given = match path {
            Some(Element::Path { id, .. }) => id.as_str() == on_path.element.as_str(),
            _ => false,
        };
        if !given {
            return Err(document_invalid(
                "the frame's path is not the request's",
                "/frame/path/element",
            ));
        }
    }
    let builtin = fonts
        .iter()
        .any(|font| matches!(font.source, model::FontSource::Builtin(_)));
    if builtin && !dpi {
        return Err(document_invalid("a builtin font needs the dpi", "/dpi"));
    }
    Ok(())
}

fn invalid_request(text: &str) -> StudioError {
    StudioError::new(ErrorCode::RequestInvalidJson, text)
}

fn document_invalid(text: impl Into<String>, field: impl Into<String>) -> StudioError {
    StudioError::new(ErrorCode::DocumentInvalid, text).with_details(ErrorDetails {
        field: Some(field.into()),
        ..ErrorDetails::default()
    })
}

/// A part of the request that fails its schema definition, at the field of
/// the first fault, as the v6 functions report a document's (`v6.rs`,
/// `parse`).
fn schema_error(member: &str, error: &ModelError) -> StudioError {
    document_invalid(
        format!("document does not match the v6 schema: {}", error.message),
        format!(
            "/{member}{}",
            error.details.field.as_deref().unwrap_or_default()
        ),
    )
}

fn template_failure(
    error: &templates::TemplateError,
    text: String,
    field: Option<String>,
) -> StudioError {
    StudioError::new(template_code(error), text).with_details(ErrorDetails {
        field,
        ..ErrorDetails::default()
    })
}

/// A refusal of the layout, as [`LAYOUT_ERRORS`] reports it.
fn layout_failure(error: &LayoutError, story: &Story, fonts: &[Font]) -> StudioError {
    let Some(&(_, code, at)) = LAYOUT_ERRORS
        .iter()
        .find(|(layout_code, _, _)| *layout_code == error.code)
    else {
        return StudioError::new(ErrorCode::DocumentInvalid, error.to_string());
    };
    let field = match at {
        At::FontSource => error.font.map(|index| {
            let source = match fonts.get(index).map(|font| &font.source) {
                Some(model::FontSource::Builtin(_)) => "builtin",
                _ => "resource",
            };
            format!("/fonts/{index}/source/{source}")
        }),
        At::RunFont => Some(match error.run {
            Some(index) if story.runs.get(index).is_some_and(|run| run.font.is_some()) => {
                format!("/story/runs/{index}/font")
            }
            _ => "/story/defaults/font".to_owned(),
        }),
        At::Runs => Some("/story/runs".to_owned()),
        At::Scale => Some("/scale".to_owned()),
        At::Dpi => Some("/dpi".to_owned()),
    };
    StudioError::new(code, error.to_string()).with_details(ErrorDetails {
        field,
        ..ErrorDetails::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every code of the layout has its row, once; a code a later layout
    /// adds falls to `document.invalid` until it has one.
    #[test]
    fn every_layout_code_has_a_row() {
        let codes = [
            LayoutErrorCode::ResourceMissing,
            LayoutErrorCode::ResourceHashMismatch,
            LayoutErrorCode::FontUnreadable,
            LayoutErrorCode::FontTooLarge,
            LayoutErrorCode::UnknownFont,
            LayoutErrorCode::BitmapPending,
            LayoutErrorCode::StoryRuns,
            LayoutErrorCode::OutOfRange,
            LayoutErrorCode::BitmapNoDpi,
        ];
        for code in codes {
            assert_eq!(
                LAYOUT_ERRORS.iter().filter(|row| row.0 == code).count(),
                1,
                "{}",
                code.as_str()
            );
        }
        assert_eq!(LAYOUT_ERRORS.len(), codes.len());
    }

    /// A story in the bitmap face laid out without a dpi, which the
    /// request's checks refuse first, would be `document.invalid` at the
    /// request's `dpi` (story E4-11).
    #[test]
    fn a_bitmap_story_without_a_dpi_is_invalid_at_the_dpi() {
        let error = LayoutError {
            code: LayoutErrorCode::BitmapNoDpi,
            font: None,
            run: None,
        };
        let story: Story = serde_json::from_value(serde_json::json!({
            "id": "s", "defaults": { "font": "b", "size": 3000 }, "text": "AB",
        }))
        .unwrap();
        let failure = layout_failure(&error, &story, &[]);
        assert_eq!(failure.code(), ErrorCode::DocumentInvalid);
        assert_eq!(failure.details().field.as_deref(), Some("/dpi"));
    }
}
