<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->

# Engine API

The contract between the Studio editor and the two WebAssembly modules that
epic E2 builds, written by story E1-09 of the mb-studio
[E1 stories](https://github.com/MakersBrain/mb-studio/blob/main/docs/stories/e1-v6-schema.md).
The TypeScript side is
[`packages/studio-editor/src/engine/engine.ts`](https://github.com/MakersBrain/mb-studio/blob/main/packages/studio-editor/src/engine/engine.ts)
in mb-studio: `Engine`, `PrinterClient`, their request and result types, the
worker message envelope and `EngineError`. This file is the Rust side: the
function E2 exports for each method, the resource store, which calls are
synchronous, what crosses as bytes, and what becomes of each of today's 33
WebAssembly functions. Section 3.3 of the
[universal editor plan](https://github.com/MakersBrain/mb-studio/blob/main/docs/universal-editor-plan.md#33-engine-api-across-wasm)
shows the API. Nothing implements it yet, and it may change until E2 ships it.
It moves to `mb-studio-sdk` in phase 2, with the Studio crates.

`crates/mb-printer-wasm/tests/engine_api.rs` reads the table of today's
functions and the `#[wasm_bindgen]` exports of
`crates/mb-printer-wasm/src/wasm/bindings.rs`, and fails when a function is
missing from the table, listed twice, or listed without being exported, or
when a row names a method that the method tables below do not list.
`crates/mb-studio-wasm/tests/engine_api.rs` does the same for the Studio
module, `mb-studio-wasm` (story E2-12), with the last table of this file,
whose rows name `Engine` methods only.

## Two modules, three places

| Client | WASM crate, npm package | Runs |
| --- | --- | --- |
| `Engine` | `mb-studio-wasm`, `@makersbrain/studio-sdk` (C1, `docs/studio-sdk-names.md`) | inline on the page for `evaluate` and `measureText`; in a worker for everything else |
| `Engine`, PDF import | the PDF module, a second module of `mb-studio-wasm`, built from its `import-pdf` feature alone (which turns on `mb-studio-render`'s), `@makersbrain/studio-sdk/pdf` (story E2-38) | loaded when the user first imports a PDF, each call in a worker and an instance of its own (story E3-51, "The PDF module's bounds") |
| `PrinterClient` | `mb-printer-wasm`, `@makersbrain/printer-sdk` | `plan` and `prepare` in the engine worker (story E2-45a); `execute` and the other methods on the page, where `execute` reaches the transports (Web Bluetooth, WebUSB, Web Serial, the local agent) |

The Studio module is one module with two hosts (spike S3 in mb-studio's
`docs/spikes/s3-wasm-size.md`). The worker compiles it with
`compileStreaming`, instantiates it, makes each inline call once so that V8
has compiled those functions, and posts the compiled `WebAssembly.Module` to
the page in its `ready` message. The page only instantiates it. The page never
compiles the module, and its first inline call does not stall. Posting a
compiled module is proven only in Chromium (S3 follow-up 2): until Firefox and
Safari are, `ready` may come without the module, and the inline host then
compiles the module itself. PDF import
(hayro) is 59 % of the module after brotli, so it is a separate module that
only the worker loads. The WASM crates have no `jsonschema` dependency: in
WASM, `validate` checks the schema with the model's own checks (product owner,
2026-12-21).

## Engine

Each method of `Engine` with the function `mb-studio-wasm` exports for it
(`js_name` in camelCase, as today), and the `mb-studio-render` function that
the export wraps. Story E1-05 adds `mb_studio_render::model::validate`,
with `Container`, `DocumentLimits`, `parse_document_json` and `validate_value`;
the other `mb-studio-render` paths are the modules of plan 3.2, which phase 2
fills with today's v5 code, which story E2-11 moved from `mb-printer-core` to
`mb_studio_render::v5` (named in brackets), and phase 4 extends.

| Method | Host | Rust export | Wraps |
| --- | --- | --- | --- |
| `Engine.buildInfo` | both | `build_info() -> String` | the crate's `BUILD_INFO`, as `mb-printer-wasm` has today; read once when the engine starts |
| `Engine.putResource` | both | `put_resource(sha256: &str, media_type: &str, bytes: Vec<u8>) -> Result<(), JsValue>` (story E2-35; `Vec<u8>` since story E2-46, so the block wasm-bindgen copies the `Uint8Array` into is the block the store keeps) | `store::ResourceStore::put` (story E2-35), in a store each instance of the module keeps |
| `Engine.retainResources` | both | `retain_resources(keep_json: &str) -> Result<(), JsValue>` (story E2-47; JSON text, as the module's other exports take their requests: the host writes `keep` as a JSON array) | `store::ResourceStore::retain` |
| `Engine.evaluate` | inline | `evaluate(source: &str, context_json: &str) -> Result<String, JsValue>` | `template::evaluate` (`mb_studio_render::v5::template::evaluate_with_context`) |
| `Engine.measureText` | inline | `measure_text(request_json: &str) -> Result<JsValue, JsValue>`, `js_name = measureText`, `unchecked_return_type = "MeasuredText"` (story E4-14; `{ metrics, clusters?, cells? }`, the JSON of `TextMetrics`, the editor's table's clusters as a `Float64Array` since decision 23 of the E4 stories, and the cells of the pieces in the bitmap face as a `Uint8Array` since decision 19's change was reviewed), `request_json` the JSON of `TextFrameRequest` (mb-studio's story E2-41; see "Synchronous calls on the inline host") | `layout::layout_frame` (story E4-10, on E4-09's parley layout; its `FrameLayout::metrics` is the `TextMetrics`, each line with its pieces, a piece in the bitmap face with its cells), with the module's text engine, after `template::resolve_derived` and `template::fill_story`, the evaluation `template::materialize` makes, where the request gives a record |
| `Engine.fields` | inline; worker too | `fields(document: &[u8]) -> Result<String, JsValue>` (story E3-04; see "The v6 functions") | `template::fields` (story E3-03) |
| `Engine.resolveRecord` | inline; worker too | `resolve_record(document: &[u8], record_json: &str, options_json: &str) -> Result<String, JsValue>`, `js_name = resolveRecord` (story E3-04) | `template::resolve_record`, or `template::resolve_record_lenient` for `"lenient": true` (story E3-04) |
| `Engine.validate` | worker | `validate(json: &[u8], options_json: &str) -> Result<String, JsValue>` (exists since story E2-40) | `model::validate(json, container, &DocumentLimits::default())`, `container` being `Container::Flat` or `Container::Package` (E1-05) as `options_json`, the JSON of `ValidateOptions`, names it; see "Validation" below |
| `Engine.measure` | worker | `measure(document: &[u8], options_json: &str) -> Result<String, JsValue>` (story E3-04) | `project::project_page`, then `layout::measure` (`mb_studio_render::v5::render::measure_with_limits` until E4) |
| `Engine.renderPage` | worker | `render_page(document: &[u8], page: &str, options_json: &str) -> Result<JsValue, JsValue>`, `js_name = renderPage`, which returns an `RgbaPage` (story E3-04) | `template::materialize` for a record, `project::project_page`, then `scene` and `backend::raster` (`mb_studio_render::v5::render::render_with_limits` until E4) |
| `Engine.export` | worker | `export_document(document: &[u8], request_json: &str) -> Result<JsValue, JsValue>`, `js_name = exportDocument`, `unchecked_return_type = "ExportedFile"` (story E3-05; since story E4-24 `{ bytes, notices }`, the file as a `Uint8Array` beside its wire notices, decision 23 of the E4 stories; see "The v6 outputs"); the worker maps `Engine.export` to it (wasm-bindgen renames any JavaScript keyword, `js_name` included, so `export` would become `_export`) | `template::materialize` for records, `project::project_page`, `impose` for a label sheet, then `scene` and `backend::pdf`, `svg`, `raster` or `cut`; `svg` with `scene::build_page` and `backend::svg` (story E4-29); until E4 the v5 backends of the PDF and PNG exports (`export::pdf_pages_physical_with_limits` as `renderBatchPdf` writes it, `sheet::pdf` as `buildSheetPdf` does, `export::png_with_limits` as `renderPng` does), and `cut` refused (`export.unsupported`) |
| `Engine.materialize` | worker | `materialize(document: &[u8], request_json: &str) -> Result<String, JsValue>` (story E3-04) | `template::materialize` (story E3-03), for each record |
| `Engine.planZoneBatch` | worker | `plan_zone_batch_v6(document: &[u8], request_json: &str) -> Result<String, JsValue>`, `js_name = planZoneBatchV6` while the v5 `planZoneBatch` stays (story E3-04) | `template::plan_zone_batch` (story E3-04), the plan of `mb_studio_render::v5::materialize::plan_zone_batch` |
| `Engine.materializeZoneBatch` | worker | `materialize_zone_batch_v6(document: &[u8], request_json: &str) -> Result<String, JsValue>`, `js_name = materializeZoneBatchV6` while the v5 `materializeZoneBatch` stays (story E3-04) | `template::materialize_zone_batch` (story E3-04), each copy filled by `template::materialize` |
| `Engine.projectForPrint` | worker; deleted by C2 | `project_for_print(document: &[u8], profile: &str, request_json: &str) -> Result<String, JsValue>`, `js_name = projectForPrint` (story E3-06; see "The print form until C2") | `template::materialize` for each record, `project::project_page` with `thermal` off, then `v5::Document::resolve_resources`, each stored resource's base64 written straight into the result |
| `Engine.planSheet` | worker | `plan_sheet_v6(request_json: &str) -> Result<String, JsValue>`, `js_name = planSheetV6` while the v5 `planSheet` stays (story E3-05) | `impose::sheet_definition` of the imposition, then `impose::plan` (story E3-05, lifted from `mb_studio_render::v5::sheet::plan`) |
| `Engine.planPrint` | worker | none of its own (story E2-45a): the worker composes the Studio module's `materialize_record` and `render_mono_page` with the printer module's `plan`, which it compiles beside the Studio module; on v6 it renders each page with `render_mono_page_v6(document: &[u8], page: &str, options_json: &str) -> Result<JsValue, JsValue>`, `js_name = renderMonoPageV6`, which returns a `MonoPage` (story E3-05) | none; see below |
| `Engine.importPdf` | worker, PDF module | `import_pdf(bytes: Vec<u8>, options_json: &str) -> Result<JsValue, JsValue>`, `js_name = importPdf`, which returns an `ImportedContent` (story E3-05; see "The v6 imports") | `import::pdf::import` (story E3-05, the normalisation lifted from `mb_studio_render::v5::pdf_import::normalize_with_limits`) |
| `Engine.importLaPoste` | worker, PDF module | `import_laposte(bytes: Vec<u8>, options_json: &str) -> Result<JsValue, JsValue>`, `js_name = importLaPoste`, which returns an `ImportedStamp[]` (story E3-05) | `import::laposte::import`: `import::laposte::extract`'s crop of each page `import::pdf` renders (story E3-05, lifted from `mb_studio_render::v5::laposte::extract`) |

`Engine.planPrint` renders and plans one print job in one worker call: the
worker materializes each record of a template, renders each page and plans
the pages with the printer module, then transfers each write's `Uint8Array`
to the page, which only executes the plan. Until E3 the v5 adapter does not
send the job in one call: the page sends its documents in parts of 16, each
of which the worker renders and keeps (`renderPrintPart`), and the last of
which also plans every kept page (`planPrintPart`); a job that fails or is
cancelled frees its pages (`dropPrint`). It has no export, so its errors
are those of the three exports it calls: `materialize_record`'s and
`render_mono_page`'s `EngineError`s, and the `plan` errors of
`fixtures/printer-errors.json` in mb-printer-sdk.

On v6 (story E3-05) the planning stays in the worker, as E2-45a put it: the
worker walks the `PrintSource`, each document's pages for its profile or the
template's pages for each record, keeps the parts of 16 and the copies, and
calls the printer module's `plan`. The Studio module only draws each page,
with `renderMonoPageV6(document, page, options)`: the page `renderPage`
draws (`options` is `RenderOptions`, its `record` an index or a row), as the
`MonoPage` that `renderMonoPage` returns for a v5 document and `plan` takes.
`plan` takes only `mono` pages, so the worker cannot plan `renderPage`'s
RGBA page; `renderMonoPageV6` stands in for `renderMonoPage` until the v5
exports go. Its errors are `renderPage`'s, but the limit of an RGBA page.
Every record of story E2-02 whose documents are of the v5 corpus, replayed
from their converted goldens through `renderMonoPageV6` and `plan`, gives
the recorded plan bytes or error text (`tests/engine_print.rs` natively,
`wasm-node-equivalence.cjs` with the printer module's Node build), but those
of `images` and `image-crop-small`, which print another raster on v6 on
purpose (question 4 of mb-studio's E1 stories).

A `Result<String, JsValue>` returns JSON text that holds no bulk bytes. A
result with bytes is a `Vec<u8>` (a fresh `Uint8Array` in JavaScript), or a
`JsValue` object whose metadata is plain values and whose bytes are
`Uint8Array`s: `renderPage` returns the pixels with the width, height, dpi
and media set on the object by the bindings, and the imports return each
resource's bytes beside its JSON metadata. The worker wraps each export in
the method's promise and posts the result.

## The v6 functions

Story E3-04 exports the five worker methods that read a v6 document,
`renderPage`, `measure`, `materialize`, `planZoneBatch` and
`materializeZoneBatch`, and two methods of the inline host, `fields` and
`resolveRecord`, which the canvas needs while the user types (mb-studio's
E3-22) and which the worker also answers, for a page without an inline host.
They are in `src/v6.rs` of `mb-studio-wasm`. The v5 exports stay beside them
until E3 moves the editor's adapter off v5, so the two zone batch functions
are exported as `planZoneBatchV6` and `materializeZoneBatchV6` until the v5
`planZoneBatch` and `materializeZoneBatch` go.

- **The document.** Each takes the document as the UTF-8 bytes of its JSON
  (`Uint8Array`), as `validate` does, so that the editor can bound it at
  the 16 MiB of a document (`boundDocument`, `request.too_large`); its other
  arguments are JSON text. The document is read as I-JSON
  (`request.invalid_json` when it is not), held to the page, element and
  resource counts of `DocumentLimits` (`document.limit_exceeded`) and to
  the schema (`document.invalid`, "document does not match the v6 schema",
  with `details.field`, the first field the schema refuses), and read with
  the model types (`request.invalid_json`), as `validate` begins, but
  without the rules: a call's document may carry the data of some resources
  and not of others, which neither container of `validate` allows. The
  schema bounds the numbers the v5 code computes with, so that a value the
  model types hold but the schema refuses cannot overflow or stall it.
- **Resources.** A resource whose `dataBase64` is absent or empty is read
  from the module's store by its `sha256`, as for a v5 document; one that
  the store lacks rejects with `resource.missing`, the field of its data in
  the v6 document, such as `/resources/2/dataBase64`. The resources the
  store refused (`resource.store_full`) travel in the call's document with
  their `dataBase64`, as a flat file holds them. The bytes the store stands
  in for are not counted in the input limit, since a package keeps its
  resources apart from its `document.json`.
- **Limits.** The functions call the v5 code with the v5 limits but the two
  resource byte limits, which take the 50 MiB of a resource that the store
  and a package accept (question 12 of mb-studio's E3 stories):
  `max_resource_bytes`, which the v5 code counts in base64, is the base64
  length of 50 MiB, and `max_decoded_resource_bytes` is 50 MiB rounded up to
  whole groups of three bytes, the estimate the v5 code makes from that
  length (`mb_studio_wasm::v6_limits`). The pixel limits stay until E4: an
  image over 25 megapixels is refused with `render.resource`, as before; a
  page over 100 megapixels with `render.too_large`. A page's resources
  together stay within the 128 MiB of base64 of an output.
- **`renderPage(document, page, options)`.** `options` is `RenderOptions`
  (`{"dpi": 203, "profile": "thermal", "record": 1}`) with the `locale` and
  `currentDate` that fill a record (`en` and `1970-01-01` when absent). With
  a `record`, an index into `data.records` or a row of strings, the
  document is first filled as `materialize` fills it. The page is projected
  in the print form (E3-01, E3-02) and drawn as `renderMonoPage` draws a v5
  page, so each converted golden gives the raster of its thermal record. A
  `mono` profile is drawn at its own dpi; a profile of another colour space
  is drawn in black and white too, at the dpi of `options`, since every
  preview and export of a design is one bit until E4 draws colour. It
  returns an `RgbaPage`, `{kind: "rgba", width, height, dpi, pixels,
  media}`: the pixels opaque black or white, four bytes each, rows top to
  bottom, and the page's media in micrometres (`widthUm`, `heightUm`,
  `continuous`), so that it is also the `rgba` form of a `PrinterPage`. A
  page whose pixels would take more than 128 MiB rejects with
  `render.too_large` before it is drawn.
- **`measure(document, options)`.** `options` is `MeasureOptions`
  (`{"profile": "thermal", "pages": ["page-1"]}`; without `pages`, the
  profile's pages, every page when it lists none). Each page is projected as
  `renderPage` projects it, at the profile's dpi (300 dpi for a profile
  without one), and measured as `measureDocument` measures a v5 document. It
  returns `MeasureResult`: for each page its elements' ink bounds in
  micrometres, under the element's id, with the zone a placement in a
  cloned zone was put in, and the union of them; and `layoutVersion`, the v5
  layout's version with the module's build (`mb-printer-layout-v1+` then
  `buildInfo`'s name, version and commit, and `-dirty`), so that it changes
  with the SDK build.
- **`materialize(document, request)`.** `request` is `MaterializeRequest`
  (`{"records": {"indices": [0, 1]}}` or `{"records": {"rows": [...]}}`,
  with `locale` and `currentDate`, `en` and `1970-01-01` when absent: the
  host passes its own date). It returns, in the records' order,
  `[{"document": ..., "copies": 2}]`: each document as `template::materialize`
  fills it (story E3-03), and `copies`, the record's copy count from the
  document's `quantityField`, a whole number from 0 to 100 or `"invalid"`,
  absent without a `quantityField`. Callers take a record's copies from
  there. More than 1,000 records reject with `request.too_many_documents`;
  the first record that does not fill, with its `template.*` code, `item`,
  its index in the request, and the field of its derived column or element
  (`/data/derived/0/expression`, `/pages/0/elements/3`).
- **`planZoneBatch(document, request)`.** `request` is `ZoneBatchRequest`
  (`{"recordCount": 5, "zones": ["a", "b"]}`). The zones are of one page,
  the page of the first: a zone of another page is `batch.unknown_zone`.
  It returns the `ZoneBatchPlan` of the v5 `planZoneBatch` for the same
  count and zones (`{"pageCount", "placements": [{"record", "page",
  "zone"}]}`), with its errors: `batch.no_zones`, `batch.duplicate_zone`
  and `batch.unknown_zone` (`details.item`, the zone selection), and
  `materialize.limit_exceeded` for more than 100 batch pages; more than
  1,000 records reject with `request.too_many_documents`, as for
  `materialize`.
- **`materializeZoneBatch(document, request)`.** `request` is
  `ZoneBatchMaterializeRequest`, a `MaterializeRequest` with `zones`. It
  returns one document per batch page: the document with that page alone,
  its zones kept, without `data`, and in each zone of the plan the elements
  of the page that E3-03 fills with the zone's record. It keeps the output
  profiles that output the page, each listing it alone when it listed
  pages, and leaves out those that list only other pages, and
  `defaultOutput` when it names one of them; when no profile outputs the
  page, the default profile (`defaultOutput`, else the first) stays,
  listing the batch page, as a document has one profile at least. Each copied element, story, group child and text
  path is renamed `<id>:record:<record>:zone:<zone>` and placed in its zone
  (`constraints.zone`), so that every story is still shown by one frame and
  the document validates. Its errors are the plan's and the records', and
  `materialize.limit_exceeded` for a page over 10,000 elements, documents
  over 128 MiB of JSON or a renamed id over 128 characters.
- **`fields(document)`.** It returns `{"placeholders": [...], "inputs":
  [...], "derived": [{"name", "expression"}]}`, the fields the document's
  expressions read and its derived columns, as `template::fields` lists
  them: what mb-studio's TypeScript `documentFields` and `documentInputs`
  give.
- **`resolveRecord(document, record, options)`.** `record` is a JSON object
  of strings, `options` `{"locale", "currentDate", "lenient"}`. It returns
  the record with the document's derived columns computed in order, or the
  `template.*` error of the first column that does not evaluate, with the
  field of its expression (`/data/derived/1/expression`). With `"lenient":
  true`, it never rejects for a column: a column that does not evaluate
  takes the text of its error after the warning sign U+26A0 and a space
  (U+26A0 then `unknown field: price`), and the columns after it are still
  computed, as the canvas shows them.

The functions rejected with existing codes only when story E3-04 added
them, as its English copy asked: a page or profile the document lacks, or a
record index it lacks, is `request.invalid_json`; a reference to nothing is
`document.invalid`; a value outside what v5 holds is `render.too_large`.
Since story E3-21, a valid document that the v5 code cannot draw yet has a
code of its own, `render.unsupported`, "This design is valid, but part of it
cannot be previewed or printed until a later update draws it.", where it was
`document.invalid`, whose message reads as if the file were broken: a stroke
or a page background that is not a solid paint, a text frame with an inset,
justified text, or a paragraph whose alignment or line height differs from
its story's defaults. Its `details.field` is the element, such as
`/pages/0/elements/3`, or the page's `background`, such as
`/pages/0/background`. Every function that projects a page gives it:
`renderPage`, `measure`, `exportDocument`, `renderMonoPageV6` and
`projectForPrint`. It stays until E4 draws all of these; the scene's codes
for what it does not draw yet (`scene.*_pending`) are E4's to map, and may
map to it. `fixtures/engine-errors.json` has a case of each method,
and `fixtures/engine-v6.json` the rasters and results that
`tests/engine_v6.rs` holds the native functions to and that
`wasm-node-equivalence.cjs` and `browser-equivalence.html` hold the module
to.

## The print form until C2

The local agent (mb-printer-cli) and the cloud (mb-print-cloud) take whole
v5 documents over HTTP, and the cloud only version 4, until C2 moves them
to v6. Story E3-06 exports `projectForPrint` for them, in `src/print.rs` of
`mb-studio-wasm`; C2 deletes it, its export and `print.too_large`. The
editor downgrades its result to version 4 itself (`downgradeSdkDocument`,
which stays in mb-studio).

- **`projectForPrint(document, profile, request)`.** `document` is the v6
  document's bytes, read as the v6 functions read it; `profile` the id of
  the output profile the job prints through, which must have a `dpi`
  (`request.invalid_json` otherwise, as for a profile the document lacks);
  `request` the JSON `{"records": {"indices": [0, 1]}, "limits":
  {"requestBytes": 6291456, "documentBytes": 6291456}, "locale": "fr",
  "currentDate": "2026-12-24"}`, every key optional. It returns `[{"document":
  ..., "copies": 2, "record": 0, "page": "page-1"}, ...]`: for each record,
  in the request's order, one v5 document for each page of the profile
  (every page when it lists none), the page projected with `thermal` off,
  the form of the editor's `toSdkDocument`, in which a QR code fitted to
  its box stays a native QR code. `records` are those of `materialize`, and
  each record fills the document as `materialize` fills it; `record` is its
  index in the request and `copies` its copies from the document's
  `quantityField`, a whole number from 0 to 100 or `"invalid"`, absent
  without a `quantityField`. Without `records` the pages print as written,
  each `{{...}}` unsubstituted, and the entries have neither `record` nor
  `copies`. More than 1,000 records, or more than 1,000 documents, reject
  with `request.too_many_documents`.
- **Resources.** Every resource of a document carries its `dataBase64`:
  those whose bytes are in the store are written from it as canonical
  base64, since neither service holds the store, once every document is
  within the limits. The result is written once, into a buffer of its
  length: each document straight into it, and each stored resource's base64
  straight from the store's bytes, so that a job takes about its own size in
  memory. A resource neither the document nor the store holds rejects with
  `resource.missing`, as for `renderPage`.
- **Copies.** Each document carries its record's copies; the result does not
  repeat documents for them. Both services take one `copies` for every
  document of a job (`{"document", "copies"}` or `{"documents": [...],
  "copies"}`; the cloud takes 1 to 100), so a job of records whose counts
  differ is several jobs, or a batch whose documents the caller repeats,
  as mb-studio's `executeBatch` decides today; repeating the documents in
  the result would repeat their resources' data in it too. A caller that
  sends a record's document twice in one request passes its index twice.
- **Limits.** `limits` are in bytes of JSON: `requestBytes` for the
  documents together, written as one JSON array (`[`, the documents with a
  comma between two, `]`), and `documentBytes` for each document. Both are
  6 MiB when left out, mb-printer-cli's default `max_document_bytes`. The
  agent holds a whole `/v1/jobs` body to that value, inside its 8 MiB
  request body limit, and the request JSON of a cloud job when it receives
  it; the cloud itself refuses a request over 8 MiB. So with the defaults a
  job is at most 6 MiB of request JSON on both routes, and the caller passes
  a `requestBytes` of at most the agent's value less what its request adds
  around the documents, on both routes, and calls once for each request it
  sends. `documentBytes` is the limit of the agent's routes of one document,
  such as validate, preview and export. Each limit is from 1 byte to 128 MiB
  (`request.invalid_json` otherwise). Each document's size counts the base64
  of its stored resources before any is written, and a job over a limit
  rejects with `print.too_large` before any document is written:
  `details.limit` is `"document"`, with `details.item`, the document's index
  in the result, or `"request"` once the documents so far are over it;
  `details.bytes` is the size of the document, or of the documents up to the
  first that takes them over; `details.limitBytes` is the limit. The order:
  record by record and page by page, the record's `template.*` error, the
  projection's errors, the validation of the projected page, then the two
  limits.

## The v6 outputs

Story E3-05 exports `Engine.export` and `Engine.planSheet` on v6, and the
page `Engine.planPrint` plans (above). They are in `src/outputs.rs` of
`mb-studio-wasm`. `exportDocument` reads its document as the functions of
story E3-04 do, from the bytes of its JSON, with their limits and store; the
v5 `planSheet` stays beside the v6 one, exported as `planSheetV6`, until the
editor's sheet panel moves to v6 (mb-studio's E3-21).

- **`exportDocument(document, request)`.** `request` is `ExportRequest`
  (`{"format": "pdf", "profile": "thermal", "records": {"indices": [0, 1]},
  "copies": 2}`) with the `locale` and `currentDate` that fill the records
  (`en` and `1970-01-01` when absent). The pages are `pages`, else the
  profile's, else every page. Without `records` the document is written as
  stored; with them each record fills it as `materialize` does and repeats
  the pages. Each record is written `copies` times (1 when absent), its
  pages in order each time; a record's `quantityField` is the caller's to
  apply. Each page is projected through the profile in the print form, as
  `renderPage` projects it.
  - `pdf` through a `label-sheet` profile writes the labels onto the sheets
    of its imposition, from `firstSlot` (the imposition's when the request
    has none), at the profile's `dpi` or 300, with `buildSheetPdf`'s code
    (`sheet::pdf`). Each label is projected at the `dpi` of the document's
    first `thermal` profile, which a converted v5 document has with its v5
    `media.dpi`, and drawn on the sheet at the sheet's dpi, as today's sheet
    panel draws a v5 label at 300 dpi: a fitted QR code is snapped to the
    dots of that `dpi`, so the sheet holds the QR code today's sheet holds.
    A document without a `thermal` profile is projected at the sheet's dpi.
    This is for E4 and E7 to revisit, when a design is drawn on paper at
    its own resolution. A preset sheet is refused with
    `request.invalid_json`: the module has no sheet catalogue, so the
    editor sends the preset's grid or slots. The profile's `marks` are not
    drawn yet.
  - `pdf` through any other profile writes one page per label at its
    physical size, at the profile's `dpi` or 300, with `renderBatchPdf`'s
    code, so a `pdf` profile without `dpi` is drawn at 300 dpi.
  - `png` writes one page of at most one record, once, at the request's
    `dpi`, else the profile's, else 300, with `renderPng`'s code.
  - `svg` writes one page of at most one record, once, as the first export
    written from the page's scene (story E4-29): the page is built as a
    scene through the profile (`scene::build_page`), with the profile's own
    `dpi` if it has one, its text frames laid out with the module's text
    engine and its resources read from the module's store, then the
    document's `dataBase64`; `backend::svg` writes it as editable vectors
    sized in millimetres, its text as outlines until story E4-30, each QR
    code and barcode with the `data-mb` markers today's export writes, and a
    filled code's template expression from the document as stored in
    `data-mb-template`. A round page is not clipped to its trim, as today's
    export clips it: the bleed shows, as in the PDF, so that a design tool
    keeps it. A scene that cannot be built is refused with the codes of the
    projection's refusals (`render.qr`, `render.qr_too_small` with `dots`,
    `render.barcode`, `resource.missing` at the resource's data,
    `render.resource`, `render.too_large`), a text frame's with the codes
    of `measureText`, each at the element's pointer.
  - `cut` is refused with `export.unsupported`, "This export format is not
    available yet.", before the document is read, until E6b; so is `svg`
    in a build without the Studio module's text layout, the PDF module's.

  It returns an `ExportedFile` (story E4-24): `bytes`, the file as a
  `Uint8Array` the module copies it into once, and `notices`, an array of
  what the file could not keep as the document asks, each once, in the
  order the pages first meet it (decision 23 of the E4 stories: the bulk
  bytes cross as a typed array beside small typed metadata). A notice has
  the shape of the wire error, `{ version: 1, code, message, details }`
  (`StudioNotice`, of the codes `StudioNoticeCode`), so that the editor's
  `ExportResult.notices`, typed `EngineError[]`, holds it as it is. Its
  codes are `export.font_outlined`, "Text in {font} was turned into
  shapes, because the font does not allow embedding.", and
  `export.font_unembeddable`, "Text in {font} was turned into shapes,
  because the font could not be embedded.", for a font whose licence
  allows embedding but which the file cannot embed, such as one with
  malformed tables. Each one's `details.font` is the family of the
  document's font whose text the file draws as outlines, as the document
  names it, at most 128 code points, for the `{font}` of its message. Unlike an error's details, a notice's may so hold a value from
  the document: the maker chose the family and sees it in the editor.
  `fixtures/engine-errors.json` lists the notice codes under `noticeCodes`,
  apart from the error codes, and `fixtures/engine-outputs.json` the
  notices of each export call. Today's PDF and PNG exports write the pages
  v5 prints, rasters that embed no font, and the SVG export draws its text
  as outlines until story E4-30, which gives it its own notices, so
  `notices` is empty; story E4-28 writes the PDF from the page scenes with
  `backend::pdf`, which draws a font whose OS/2 `fsType` forbids embedding,
  or a face krilla cannot read or subset, as outlines and reports each such
  family (`PdfNotice::FontOutlined` and `PdfNotice::FontUnembeddable`,
  mapped by `Notice::from_pdf`). In that
  PDF a reader can select, search and copy the text of the stories in
  outline faces, in the order the pages draw it; text in the built-in
  bitmap face, a barcode's human-readable line included, is drawn as
  rectangles of dots and gives no text until story E4-52 (decision 24 of
  the E4 stories), and text drawn as outlines gives none.

  The request is refused with `request.invalid_json` for a profile or a
  page the document lacks, `dpi` on another format than `png`, `firstSlot`
  on another output than a label sheet, an empty `pages`, or a `png` or an
  `svg` of more than one page, record or copy; with `request.empty_batch` for no record;
  with `request.too_many_documents` for more than 1,000 records, 100 PDF
  pages or 1,000 sheet labels; with the `sheet.*` codes of the layout and
  its plan, checked before any label is drawn; with `request.too_large`
  where it would copy over 64 MiB of resource data into its pages (below);
  then with the errors of the records, the projection and the validation,
  record by record, a page's with `item`, its record's index in the
  request, as a record that does not fill has it, and with those of the v5
  export.

  Each record is filled and its pages projected in turn, and the labels of
  a sheet are borrowed once for all their copies. Each page projected
  shares the bytes of the document's resources: a resource from the store
  as every v6 function shares it, and an inline resource too, whose
  `dataBase64` the export decodes once into a copy of the module's store
  that every page reads (`ResourceStore::clone_with_ceiling`), where
  copying its data into each page took some 3 GB for a 2.25 MB image on
  1,000 labels and stopped the module. Only data that is not the canonical
  base64 of bytes with the resource's SHA-256 is still copied, which the
  validation then refuses; the export is refused with `request.too_large`
  before any record is filled when that data times the pages projected is
  over 64 MiB. A sheet of 1,000 labels takes about 110 MiB natively with or
  without such an image (`tests/export_memory.rs`), and some 8 to 14 s in
  the module, in one synchronous call; a batch PDF stops at 100 pages, so
  the editor exports a larger batch in parts.

  The batch PDF and the sheet PDF of the `template` golden filled with three
  records equal, byte for byte, the PDFs that today's editor gets from
  `renderBatchPdf` and `buildSheetPdf` for the corpus's v5 `template` file
  with the same records (`fixtures/engine-outputs-today.json`, which
  `scripts/generate_outputs_today_fixture.ts` writes from an mb-studio
  checkout by running its batch and sheet panels' code; the PDFs have no
  creation metadata). Every converted golden whose thermal record is its v5
  raster exports through its thermal profile the PNG and the PDF that
  `renderPng` and `renderBatchPdf` write of its `thermal-input` document
  (`tests/engine_outputs.rs`).
- **`planSheetV6(request)`.** `request` is `SheetPlanRequest`
  (`{"itemCount": 5, "label": {"width": 60000, "height": 22000},
  "imposition": {...}}`, every length in micrometres, as the profile holds
  it), with `dpi`, the dpi of the sheets, which the raster limits read: the
  profile's, 300 when absent. The imposition is read as a layout by
  `mb_studio_render::impose::sheet_definition`: a grid in its `fillOrder`,
  explicit slots in the order the profile lists them (a v5 explicit layout
  has no fill order), the first sheet from its `firstSlot`. It returns the
  `SheetPlan` of the v5 `planSheet` for the same layout, with the layout's
  id the sheet's kind (`grid` or `explicit`), since a v6 imposition has no
  layout id, and the same `sheet.*` codes; a preset sheet is
  `request.invalid_json`, more than 1,000 labels
  `request.too_many_documents`.

The sheet layouts and the plan moved from `mb_studio_render::v5::sheet` to
the version-neutral `mb_studio_render::impose` (E2 question 2), which builds
with the `model` or `v5` feature; `v5::sheet` re-exports the types and wraps
the plan under its names and error texts, and still draws the sheets of v5
documents. One v5 result changes: a length whose dots overflow 64 bits,
which no sheet has (some 7 x 10^18 micrometres at 65,535 dpi), gives
`sheet.geometry_overflow` from `planSheet` and `buildSheetPdf`, where the
v5 conversion wrapped it to another number of dots.
`fixtures/engine-outputs.json` records the SHA-256 of what a few
calls return natively, for `wasm-node-equivalence.cjs` and
`browser-equivalence.html` to hold the module to.

## The v6 imports

Story E3-05 exports `Engine.importPdf` and `Engine.importLaPoste` from the
PDF module, beside `normalizePdf` and `extractLaPostePdf`, which stay until
the editor moves to the new pair. They are in `src/imports.rs` of
`mb-studio-wasm`. Each takes the PDF's bytes and its options as JSON text,
and returns what the editor inserts in v6 terms, where the old pair returns
grey pixels that the editor encodes as PNGs itself on an `OffscreenCanvas`.
Each image is the grey pixels of the old pair as an eight-bit grey PNG,
with the pixel density of the import's dpi, encoded in Rust with the png
crate of the PNG export, and comes with its bytes, a `Uint8Array`, and its
`resource`: `image/png`, its length and its SHA-256, without a name or
`dataBase64`, ready for `putResource` and the blob store.

- **`importPdf(bytes, options)`.** `options` is `PdfImportOptions`
  (`{"dpi": 300, "pages": [1]}`): the pages, counted from 1, in the order
  to import them, or every page when absent. It returns `ImportedContent`:
  each page with its `sourcePage`, its `size` in micrometres and one image
  element that covers it, stretched to it (`fit` `stretch`, at 0,0 and of
  the page's size), and the `resources` the elements show, each once, in
  the order they first appear, so that two pages of the same pixels share
  one. The element's id is `pdf-page-<page>`, from the page's number, so
  that an import gives the same ids each time; the editor gives each
  element a new id when it inserts it, as it does for a paste. The pages
  are rendered as `normalizePdf` renders them, each page's pixels dropped
  once its PNG is made.
- **`importLaPoste(bytes, options)`.** `options` is `LaPosteImportOptions`
  (`{"format": "L24A", "dpi": 203, "pages": [1]}`, `dpi` 203 when absent,
  the format's code in any case, as `extractLaPostePdf` reads it). It
  returns `ImportedStamp[]`: the occupied stamps of the pages, page by page
  in slot order, each with its `sourcePage` and `slot`, both from 1, its
  `size`, 63.5 by 33.9 mm, and its `image`, whose PNG decodes to the grey
  pixels `extractLaPostePdf` cuts for the stamp on the same platform. It
  renders only the pages it is given, so a page outside them that is not A4
  does not refuse the import, and checks the format before it reads the
  PDF. Where today's `inspectLaPoste` drops a listed page the PDF lacks,
  `importLaPoste` refuses it, as `importPdf` does (below). A stamp has
  no element: the editor makes the slot's document around it, as today.

Both read the PDF within the limits of the old pair: 16 MiB of input
(`request.too_large`), then 8 MiB of PDF, 100 pages whichever are asked
for, and 33,554,432 pixels, a quarter of the output limit, for a page and
for all the pages rendered (`pdf.too_large`), each checked before a page
is rendered. `importPdf` also holds a page to the 25 megapixels of an image
the renderer draws (`pdf.too_large`), since each page becomes an image: an
A4 page at 300 dpi is 8.7 megapixels, at 520 dpi too many. The options are
refused with `request.invalid_json` when they do not parse, for a `dpi` of
0 or over 65,535, and for an empty `pages`; a listed page that is 0, listed
twice or past the last page is `request.invalid_json` with `details.item`,
its index in `pages`. A page over 100 m a side, which a v6 page cannot be,
is `pdf.too_large` with `details.page`, its index from 0; a page under a
micrometre is `pdf.invalid`, which hayro, which reads a page of less than a
point as a point, never gives. The other refusals are those of the old
pair, with the same codes. No refusal adds a code.

The imports moved from `mb_studio_render::v5` to the version-neutral
`mb_studio_render::import` (E2 question 2): `import::laposte`, which builds
with the `model` or `v5` feature, holds the formats and the crop;
`import::pdf`, with `import-pdf`, the rendering, with limits of its own
that `v5::pdf_import::import_limits` reads from the processing limits; and
`import::GrayRaster` the grey pixels, which `v5::raster` re-exports with
its dithering. `v5::laposte` re-exports `import::laposte`, and
`v5::pdf_import` re-exports its error and wraps `import::pdf::normalize`
under its names, with the same error texts, so `normalizePdf` and
`extractLaPostePdf` give the results they gave:
`fixtures/pdf-import/records.json` holds them, raster by raster, in the
Node and Chromium runs.

The stamps of the L24A and L16A cases of the records decode to the pixels
`extractLaPostePdf` cuts on the same platform, and in Node and Chromium to
the SHA-256s of `records.json`, which are the pixels the editor's
`inspectLaPoste` gives today. `tests/imports.rs` checks the first natively:
the same pages, slots, sizes and raster sizes, and PNGs that decode to the
pixels `extract_laposte_pdf` cuts; each page of `importPdf` decodes to
`normalize_pdf`'s pixels and makes a valid v6 document. The pixels are
compared, not the PNG bytes or their hashes, since today's editor encodes
them on an `OffscreenCanvas`, whose bytes differ between browsers. hayro
draws some pixels otherwise natively than in WebAssembly (12 of the 55
stamps, and 2 of the 9 pages, of the records), so the records' SHA-256s
are the module's, and `wasm-node-equivalence.cjs` and
`browser-equivalence.html` decode the module's PNGs and hold their pixels
to them. The test pins the PNG SHA-256 of one page and one stamp whose
native pixels are the records', so that a change of the png crate or of
its settings shows as a change of the resources' hashes. The test also feeds large and
hostile PDFs, each refused with its typed error before it is rendered past
the limits.
hayro bounds neither a stream's decompressed size nor an embedded image's
dimensions, so a small PDF can inflate to gigabytes. Story E3-51 bounds the
module instead: its memory, and each call's worker and time ("The PDF
module's bounds").

## The PDF module's bounds

Story E3-51 bounds what one PDF can cost the module that reads it, rather
than what hayro decodes: a bound inside hayro's decoders would miss what is
not decoding, such as a sampled function's table, an ICC profile, a shading
or a JBIG2 symbol dictionary, and every PDF that never finishes.

- **Memory.** The PDF module is linked with a memory maximum of 512 MiB
  (`--max-memory=536870912`, `scripts/build_wasm_packages.sh`). Its memory
  section declares it, so every instance refuses to grow past it, in Node
  and in browsers alike; `wasm-node-pdf-bounds.mjs` and `browser-pdf.html`
  check the section and a `memory.grow` past it. The Studio module has no
  maximum.
- **A worker for each call.** `@makersbrain/studio-sdk/pdf` is the package's
  wrapper of the module (`js/pdf_host.js`): `normalizePdf`,
  `extractLaPostePdf`, `importPdf` and `importLaPoste` take the module's
  arguments, then an optional `{signal}`, and return promises. Each call
  runs in a worker of its own, a module worker in a browser and a worker
  thread in Node, in an instance of its own, and the wrapper terminates the
  worker once the call is answered, so a PDF that exhausts the module or
  never finishes costs one worker, and the next call starts clean. The
  module is compiled once and posted to each worker. A call copies its PDF
  bytes when it is made, to a buffer the worker is given, transferred, since
  a view posted as it is would take its whole buffer with it; bytes over the
  module's input limit, 16 MiB (`PDF_INPUT_BYTES`), reject at once with the
  module's `request.too_large`, without a worker. Calls run one at a time
  for each importer, the others waiting first in, first out, so an importer
  holds one instance at a time; the four functions share the default
  importer. A call whose signal fires while the module compiles ends there
  and lets the next start; a host's `module` promise that never settles
  leaves each call waiting until its signal fires.
  `createPdfImporter({module, startWorker, timeMs})` makes one of its own,
  from a compiled module and a way to start the worker for a host that makes
  them, such as mb-studio's engine worker, which compiles the module itself.
  Its `startWorker` starts the export `@makersbrain/studio-sdk/pdf/worker`
  as a module worker, served beside the files it imports or bundled as a
  worker by the host's bundler. The worker is a script of the package, so a
  policy of `worker-src 'self'` allows it. `/pdf/web` and `/pdf/node` stay
  the module itself, synchronous, without a worker or a time limit, for a
  host that isolates it under the same bounds and for the tests of its
  results. Its memory stops at 512 MiB too, but an instance that has refused
  a PDF for memory, thrown from a panic or trapped is not used again: its
  memory stays grown, a second panic aborts it, and a later call can trap.
- **Errors.** A call that runs out of the module's memory rejects with
  `pdf.too_large` and `details.limit` `"memory"`. It does so in three ways:
  an allocation that cannot fail aborts the module, a trap the wrapper reads
  as memory; one whose caller unwraps it panics, as hayro does when its
  image scaler runs out, and the module's panic hook throws the error; and
  one whose caller goes on without it ends a call that the module answers
  with the error, since its result may lack what the allocation was for. The
  module's allocator notes each allocation that fails
  (`wasm/alloc_watch.rs`, the crate's only unsafe code, in the PDF module's
  build alone). A call that has not answered when its time is up rejects
  with `pdf.too_large` and `details.limit` `"time"`. Any other panic of the
  module throws `pdf.invalid`, and any other trap is `pdf.invalid`, a stack
  overflow included, which is a `RangeError` in V8 and JavaScriptCore and an
  `InternalError` in Firefox. No code is added. The wrapper's errors are
  plain wire objects, as the module's are. A worker that cannot start, or
  that stops without answering, rejects with an `Error`, not a wire error,
  for the host to report as its own failure. A call whose signal fires
  rejects at once with the signal's reason, and its worker is terminated.
- **The time limit**, 32 s (`PDF_TIME_MS`): three times the slowest
  legitimate import measured when it was set, 2.64 s (`importPdf` of every
  page at 300 dpi of a logo of the review's corpus, in Node on an
  i7-13700K), at the four times slower CPU that stands in for a mid-range
  phone in mb-studio's spikes. A 600 dpi A4 scan in CMYK JPEG, which the
  second review of story E3-51 measured later, imports in 2.3 to 3.1 s on
  that desktop, and 3.2 to 3.9 s in that review's runs, so at the phone's
  factor the limit is two to two and a half times its import, not three.
  Firefox's own time is not measured: Playwright's Firefox ran the module
  seven to ten times slower than Chromium, which says more of that automated
  build than of Firefox. No PDF of `fixtures/pdf-bombs` reaches the limit:
  the memory bound answers each within 0.7 s.
- **What the bound costs.** Legitimate PDFs peak, in the memory of an
  instance of their own: at 167 MiB at most for the 396 PDFs of the review
  of story E3-51 (the first page at 300 dpi, every page at 300 dpi with
  `importPdf`, and L24A stamps at 203 dpi), 57 MiB for
  `fixtures/pdf-import`, 87 MiB for the review's stress PDFs, 82 MiB for a
  600 dpi A4 scan in CCITT Group 4 or in grey JPEG, 208 MiB in colour JPEG
  and 240 MiB in CMYK JPEG, and 217 MiB for a vector page of 400 by 590 mm
  at 300 dpi, near the 33-megapixel limit of a page. The maximum is 2.13
  times the largest. A worker adds 29 to 48 ms to a call in Node and 6 ms in
  Chromium on that desktop; the first page of `vector-a4.pdf` at 300 dpi
  takes 96 to 152 ms in a worker and 53 to 85 ms in the module directly in
  Node, 74 and 54 ms in Chromium. Over the bombs, a Node process grew by 508
  MiB at most and Chromium's renderer by 493 MiB; a worker alone grows a
  Node process by about 9 MiB.
- **What it refuses.** A 600 dpi A4 scan with a soft mask of the page's
  size, which ImageMagick writes for an image with an alpha channel, needs
  531 MiB at 300 dpi in grey and 601 MiB in colour, and is refused with
  `pdf.too_large`, `"memory"`; the grey one still imports at 203 dpi, in 397
  MiB, and the colour one is refused there too (600 MiB). A 600 dpi A4 scan
  as a 16-bit RGB PNG, as img2pdf writes one (241 KB), is refused with
  `"memory"` too, after 6 to 9 s on the desktop, so on a phone it may reach
  the time limit first and be refused with `"time"`; without the maximum it
  took 7.4 to 7.7 s and grew the process by 1,267 MiB. hayro expands an
  image with a soft mask to RGB and RGBA at its own resolution before it
  scales it, some 13 bytes a pixel. Rendering a page in parts would not
  help: the cost is the image's, which hayro decodes whole for any part of a
  page. hayro scaling the image and its mask apart, as it scales an image
  without one, would bring them to about 210 MiB; that is a change to hayro,
  left to a story of its own.
- **Natively**, `mb_studio_render::import::pdf` is unbounded: memory is the
  process's and time its caller's. A native caller that takes untrusted PDFs
  runs the import in a child process with a memory limit, such as
  `RLIMIT_AS` on Linux, and a timeout, and kills it past them.

## PrinterClient

Each method of `PrinterClient` with the function `mb-printer-wasm` exports for
it. Eight of the exports exist today: six under the method's name, and
`definitions` and `execute` under today's `printerCapabilities` and
`executePlan`. `plan` and `parseStatus` exist in a first form since story
E2-09 (below); `prepare` is new.

| Method | Rust export | Wraps |
| --- | --- | --- |
| `PrinterClient.buildInfo` | `build_info() -> String` (exists) | `BUILD_INFO` |
| `PrinterClient.definitions` | `printer_capabilities() -> String` (exists, `printerCapabilities`) | `capabilities::bundled` |
| `PrinterClient.mediaPresets` | `media_presets(model: &str)` (exists) | `media::presets_for` |
| `PrinterClient.matchMedia` | `match_media(model: &str, width_mm: f64, height_mm: f64)` (exists) | `media::match_media` |
| `PrinterClient.prepare` | `prepare(pages: js_sys::Array, raster_json: &str) -> Result<js_sys::Array, JsValue>` | `raster::prepare` (dithering moves there in phase 4, plan 3.2) |
| `PrinterClient.plan` | `plan(model: &str, pages: js_sys::Array, options_json: &str) -> Result<JsValue, JsValue>` (exists in a first form since story E2-09, below), each page carrying its own media | `raster::prepare` for grey and colour pages, then `language::PageLanguage::plan` of the model's page language (`protocol::plan_with`, within `limits::PlanLimits`). `options_json` carries the operator's extra feed of a continuous job (`extraFeedBeforeUm`, `extraFeedAfterUm`, as `page::ContinuousJobOptions` requires today), which the model's `continuousMedia` bounds (`minimum_extra_feed_mm`, `maximum_extra_feed_mm`) |
| `PrinterClient.statusPlan` | `status_plan(model: &str)` (exists) | `PageLanguage::status_plan` (`protocol::status_plan`) |
| `PrinterClient.parseStatus` | `parse_status(model: &str, frames: js_sys::Array) -> Result<String, JsValue>` | `PageLanguage::parse_status` (`protocol::brother_parse_status`, `protocol::phomemo_parse_status`), then `media::match_media` to name the media |
| `PrinterClient.execute` | `execute_plan(plan, transport, timing, signal, on_progress)` (exists, `executePlan`) | `mb_printer_executor::execute_with_options` |

A page in `pages` is an object with `kind`, `width`, `height`, `dpi` and a
`Uint8Array` of pixels (or of PDF bytes), as `PrinterPage` in `engine.ts`
describes; the bindings read each `Uint8Array` without going through JSON.
`plan` returns the plan with each write's bytes as a `Uint8Array`, which the
editor's `ProtocolPlan` already holds; today `renderProtocolPlanWithOptions`
writes them as JSON arrays of numbers.

The first form of `plan` and `parseStatus`, and `renderMonoPage` on the
Studio side, let the editor print in two steps while one package holds both
halves (story E2-09):

- `renderMonoPage(documentJson)` renders a v5 document to the page its
  thermal print plans from: `{ kind: "mono", width, height, dpi, pixels,
  media: { widthUm, heightUm, continuous } }` (`MonoPage` and `PageMedia` in
  the package's types), the render dithered with the document's own setting
  and packed most significant bit first. It wraps
  `mb_printer_wasm::render_mono_page`. E3 replaces it with
  `Engine.renderPage`.
- `plan(model, pages, optionsJson)` takes those pages, each with its own
  media in micrometres, instead of one `media_json` for the job: the head
  fitting, the batch checks and the continuous length check read each page's
  media, which rows at a dpi cannot give back exactly. `optionsJson` is the
  options JSON of the print exports plus `batch`, read as
  `page::JobOptions::from_json` reads it. It returns today's plan JSON, the
  writes as JSON arrays of numbers, until story E2-37 turns them into
  `Uint8Array`s. It refuses `pages` that is not an array, and a page that
  is not `mono`, whose `pixels` is not a `Uint8Array` packed to its width and
  height, or whose media size is not a positive whole number of micrometres.
  More than 1,000 pages get the job's count error, as the batch call gave
  it, without being read. Each input is held to 16 MiB as before: each
  document in its own `renderMonoPage` call, the options in `plan`. One
  limit is new, which the batch call that renders and plans in one go does
  not have: the packed pixels of all the pages of one `plan` call together
  are at most 50 MB (`PlanLimits::max_total_pixels`, 400 million dots), so
  that the bindings never copy more out of JavaScript. A batch of 255 long
  labels, 62 x 200 mm at 300 dpi, reaches it. It wraps
  `mb_printer_wasm::plan_json`, which calls `page::plan_pages`.
- `parseStatus(model, frames)` takes the frames as `Uint8Array`s and returns
  JSON: the model's `protocol`, the status (`protocol::brother_parse_status`
  of the last frame for a Brother printer, `protocol::phomemo_parse_status`
  of all the frames for the Phomemo families) and, for a Brother printer, the
  `media` preset that `media::match_media` names, left out when none
  matches. It refuses the printers that `statusPlan` refuses, frames that are
  not an array, and more than `max_status_frames` (100,000) frames before
  reading any, a Brother printer included. It wraps
  `mb_printer_wasm::parse_status_json`.

For every plan record of story E2-02, `plan` of the `renderMonoPage` pages
gives the plan text, or the error text, of `renderProtocolPlanWithOptions`
or, with `"batch": true`, of `renderProtocolBatchPlanWithOptions`, byte for
byte (`tests/thermal_plan_records.rs` natively and
`wasm-node-equivalence.cjs` in Node). One document of the records,
`v5/image-crop-small`, does not render: its nine records hold the text
`canvas is too large`, which `renderMonoPage` threw before story E2-36, and
it now rejects with `render.too_large`, the code that the text stands for in
`fixtures/engine-errors.json`, which the Node test checks. Every other error
text of the records is the printer module's.

## Resource store

- `putResource(sha256, mediaType, bytes)` stores the bytes of one resource
  under their SHA-256, written as 64 lower-case hex digits. It hashes the
  bytes and refuses a mismatch with `resource.hash_mismatch`; it refuses more
  than the 50 MiB of a resource (`DocumentLimits::max_resource_bytes`, which
  E1-05 adds; `store::MAX_RESOURCE_BYTES`) with `resource.too_large`, before
  hashing. Storing the same hash again hashes nothing and succeeds when the
  bytes are the ones held; other bytes cannot have that hash and are refused
  as a mismatch. So callers may put a resource whenever they are unsure, and
  each resource is hashed once. A new resource whose bytes would take the
  store over the 256 MiB it holds in all (`store::MAX_STORE_BYTES`) is
  refused with `resource.store_full`, before hashing (story E2-47); a put of
  a hash the store holds adds no bytes and is never refused so. The errors
  are wire errors as in "Errors" below, without `details`.
- A put takes the module's memory of its bytes once (story E2-46): the
  module keeps the block the glue copies the `Uint8Array` into, with no
  second copy, and frees it before returning when the store already holds
  the hash or refuses the put. WebAssembly memory never shrinks, so a re-put
  still grows it by the bytes when no free block is large enough; a host
  that knows the store holds those bytes can skip the put. Knowing only that
  it holds the hash is not enough: a damaged document's other bytes under a
  held hash are refused as a mismatch, and its call then reads them as it
  did, while a skipped put would leave the call to read the held bytes.
- A document names a stored resource by its `sha256` and an empty data
  field: in a v5 document an empty `dataBase64`, which the v5 schema allows.
  Every function that reads a v5 document reads such a resource from the
  store (`v5::Document::resolve_resources`) and does not hash it again, so
  validation hashes only the resources that carry their data. A version 4
  document never reads from the store: its empty data is an empty resource,
  as before, whatever its `sha256`. A resource
  whose `sha256` is the hash of zero bytes (`e3b0c442...b855`) and that has
  no data is a real empty resource, and one whose `sha256` is not 64
  lower-case hex digits can be in no store: both are read as before. A
  store-backed document gives every result and every error of the same
  document with its data, and the same error text: the 16 MiB input limit counts the base64 the store
  stands in for, before any other check of the request, and the v5 limits and
  the output limits of materialization count each stored resource as its
  base64, so a v5 render keeps its 8 MiB limit per resource until E4, while
  the v6 functions of story E3-04 take 50 MiB ("The v6 functions" below). One
  difference remains: a JSON syntax error after an emptied resource reports
  the column of the text the module was given, which is shorter. And the
  limits count only the data the store stands in for: a caller that empties
  other data than a stored resource's, such as a copy of it elsewhere in the
  document, sends less text, and the input limit counts that. Embedded fonts
  are resources too, and go through the same store. A materialized document
  comes back with the stored resources' data still empty.
- A method that reads a resource the store does not hold rejects with
  `resource.missing`, before it reads anything else, and the field in its
  input that stands for the bytes: the empty data, such as
  `/resources/0/dataBase64`, or `/1/resources/0/dataBase64` for the second
  document of a batch; or, in a request that names a resource only by its
  hash, the field that names it, such as `/fonts/0/source/resource` in a
  `measureText` request, whose `Font` records carry no data. Every
  document function of the Studio module rejects so, `validateDocument`
  included, which rejects with nothing else. The engine never fetches
  resources. The PDF module (story E2-38) reads no document and has no
  store: its functions take the PDF's bytes.
- Each host keeps its own store, in its own instance's memory. The inline host
  keeps only what its calls read, the fonts: the resources whose `mediaType`,
  which `putResource` is given, is `font/*`. The worker
  keeps every resource. `Engine.putResource` copies a font into the inline
  store first, then transfers the buffer to the worker, so the caller's
  `Uint8Array` is detached by the call.
- A store keeps a resource until `retainResources(keep)` leaves its hash
  out (story E2-47, decision D3 of mb-studio's E2-42 record). The editor
  sends the SHA-256s of every resource and embedded font that the documents
  it holds open and any running job use, at once when a document is closed
  or replaced and before any call for the next, and debounced for edits
  inside an open document; each host drops the rest, so the next document's
  puts reuse the freed space. A hash in `keep` that the store does not hold
  changes nothing, and a later call that names a dropped resource puts it
  again. Text that is not a JSON array of strings, or a string in it that is
  not 64 lower-case hex digits, rejects with `request.invalid_json`, an
  existing code, and leaves the store as it was. Calls run one at a time in
  a host, so `retainResources` never drops bytes that a running call reads.
  WebAssembly memory never shrinks: dropping frees space for later puts, and
  freed blocks do not merge into one larger block, so a resource larger than
  any freed block still grows the memory by its size.
- Each store also holds at most 256 MiB in all (`store::MAX_STORE_BYTES`):
  a put that would take the bytes it holds over that rejects with
  `resource.store_full`, so that open documents with many large images
  cannot grow a worker's memory until it traps. The ceiling counts the bytes
  held, not the memory: with the fragmentation above, the memory can reach
  about twice the bytes held. mb-studio's worker writes a refused resource's
  data into each call that needs it, as for its other refusals, so the call
  gives the same result; the module's 16 MiB input limit bounds that data per
  call.
- A test build of the Studio module, with the `hash-count` feature of
  `mb-studio-wasm`, also exports `resourceHashCount()`, how many resources
  the module has hashed (the store's puts and the hash checks of
  validation). The package never ships it: it is in
  `src/wasm/hash_count.rs`, apart from `bindings.rs`, and the tests of each
  resource hashed once (`tests/resource_store.rs`) read its Rust twin.
- A test build with the `small-store` feature of `mb-studio-wasm` lowers the
  ceiling of the module's store to 1 KiB (`SMALL_STORE_BYTES`), since no
  request of JSON arguments can carry 256 MiB (story E2-47). In a
  WebAssembly build it is the ceiling of the instance's store. Natively,
  where `cargo test --all-features` builds every test with the feature, a
  thread's store keeps 256 MiB and only `with_small_store` lowers it, so the
  tests that put more than 1 KiB run as without it; the `resource.store_full`
  case of `fixtures/engine-errors.json` runs in it. The package never ships
  the feature.

## Validation

`validate(json, optionsJson)` is exported since story E2-40, for E3, which
moves the editor to it; no call site uses it before then. `json` is the
document's bytes, a flat `.mbs.json` file or a package's `document.json`,
and `optionsJson` the JSON of `ValidateOptions`, `{"container": "flat"}` or
`{"container": "package"}`. It returns the JSON of `ValidationResult`:

- `{"valid": true, "document": ...}` for a document `model::validate`
  accepts: the document as the model types write it, so with the schema's
  defaults filled in (`"opacity": 1000`, `"locked": false`, ...), which
  `validate` accepts again and returns unchanged;
- `{"valid": false, "errors": [...]}` for one it refuses: at most 100 wire
  errors of the codes of `mb_studio_render::model::ErrorCode`
  (`document.schema`, `document.reference`, `document.too_large`, ...),
  each with the fixed message of its fault, which can differ between faults
  of one code (rule 7 has three), and `details.page` and `details.field`, a
  JSON pointer of schema names and indices, cut at a segment to at most
  256 bytes, which `isEngineError` takes.

A refused document is a result, as `EngineError`s in `errors`, and not a
rejection: an input over the 16 MiB of a document is the result
`document.too_large`, whose message tells a flat file from a package. The
call rejects only for its options, with the codes of the exports:
`request.too_large` over the encoded input limit and `request.invalid_json`
for options that do not parse, name another container or have another key.
The worker passes the result on as it is.

mb-studio's helper (`validateV6` in `printer-sdk-adapter.ts`) sends only
`{container}` of the `ValidateOptions` it is given, so a key that a later
`ValidateOptions` gains is never refused as another key. It also cuts an
input over 16 MiB to 16 MiB and one byte, on the page before the worker and
again before the module, which gives the same `document.too_large` result
without copying the rest into the worker or the module's memory.

`fixtures/engine-errors.json` holds the rejections among its cases and, in
`validationCases`, the result of every v6 fixture of story E1-05
(`fixtures/v6/`): every valid fixture is accepted as a flat file and, without
the `dataBase64` of its resources, as a package's `document.json`; every
fixture of `invalid/` is refused with `document.schema`, read either way;
every fixture of `invalid-semantic/` is refused, read as the container that
`SEMANTIC` in `mb-studio-render`'s `tests/validate.rs` names, with the codes
it lists, which `tests/engine_errors.rs` checks against that table; and no
error holds the fixtures' marker `USERDATA-7f3a`.
`tests/engine_errors.rs` runs them natively, `wasm-node-equivalence.cjs`
and `browser-equivalence.html` in Node and Chromium. The Studio module
carries the `model` feature of `mb-studio-render` for it, without
`jsonschema` (see "Two modules, three places").

## Synchronous calls on the inline host

`evaluate` and `measureText` are the only synchronous methods. They run in the
page's instance, return directly and throw an `EngineError`. They exist for
the canvas while the user types: a template preview and the layout of one text
frame, in the 16 ms budget of a keystroke (spike S2). `measureText` is a
layout call with parley, never a raster measure: today's `measureDocument`
rasterises every element and costs 55 ms per call at 4x CPU throttling (S3).
`buildInfo` is a property, read once when the engine starts. Every other
method, `putResource` and `retainResources` included, returns a promise,
because it runs in the worker or in both hosts.

`evaluate` is exported since story E2-39. Its `context_json` is the JSON of
`EvaluationContext` without `now`: `{ "record": { "name": "value" },
"locale": "fr", "currentDate": "2026-12-24" }`, the record's values strings,
`locale` `en` and `currentDate` `1970-01-01` when absent, as
`template::evaluate` takes them, and any other key refused. A `Date` is not
JSON, so the inline host maps `now` to `currentDate` (its UTC date) where
`currentDate` is absent, as mb-studio's TypeScript evaluator reads them. It
gives the result or the error of `evaluateTemplateContext` with the same
record, locale and date: a `template.*` code, or `request.too_large`, and
`request.invalid_json` for a context that does not parse or has another key
(`fixtures/engine-errors.json`).

`measureText` is exported since story E4-14 (`src/text.rs`). It takes one
text frame's request, the JSON of mb-studio's `TextFrameRequest`, never the
document.
mb-studio's story E2-41 (`docs/spikes/e2-41-measure-text.md` there) measured
a 200-page document at 4x CPU throttling: reading it straight into the model
types (`serde_json::from_slice::<StudioDocument>`, no schema, no rules)
takes about 15 ms at the p95, the whole keystroke budget before any layout.
The request holds:

- `frame`, the text frame as the document holds it; `story`, the story it
  shows; `fonts`, each font that the story's defaults and runs name, once,
  whose bytes the inline store holds by `source.resource`; and `path`, the
  path element of the same page, only for text set along a path. v6.0 has
  no named styles and no font fallback (an italic is a synthetic slant), so
  the fonts the story names are all that its layout reads. Threaded frames
  are refused in v6.0; flow mode will need the thread's frames. A frame on
  a path is laid out in its box: the scene sets it along the path (story
  E4-13, `layout::layout_on_path`), but `measureText` does not yet. A
  frame in the bitmap face stays in its box when it does, as the scene
  sets it straight (E1 decision T8) and `layout_on_path` refuses it.
- `dpi`, an integer from 72 to 2400 as a profile holds it, required when a
  font in `fonts` is `builtin`: `bitmap-8x8` lays out in whole dots, so its
  line breaks depend on the dpi. The canvas passes the dpi it shows the
  face at, which every output without a dpi of its own lays the face out at
  too (decision 20 of the E4 stories): the dpi of the document's default
  profile (`defaultOutput`, else the first profile), else the first
  `thermal` profile's, else 300. The scene lays the face out at the same
  dpi through the profile the canvas shows (story E4-11), so the cells of
  a piece in the face (`bitmap`, below) are the scene's. Outline faces
  ignore it. The layout's own `layout.bitmap_no_dpi` never reaches the
  module: a `builtin` font without `dpi` is refused first (below).
- `record`, the selected record whose values the canvas shows, with
  `derived` (the document's `data.derived`), `locale` and `currentDate`,
  which default to `en` and `1970-01-01` as `evaluate` takes them. With a
  record, the story's text and runs are evaluated as
  `template::materialize` evaluates a record (the record's fields, then the
  derived columns in order, each run keeping its style, runs left empty
  dropped and neighbours of one style merged) and then laid out. Without
  one, the story is laid out as written, each `{{...}}` unsubstituted.
- `scale`, the editor's fallback for a shrink-to-fit frame whose search
  misses the keystroke budget (story E4-10, mb-studio's E4-40 record): the
  frame is laid out at this scale, in permille, in one layout, instead of
  searched. Any other frame ignores it.
- `table`, `true` to add the editor's table to the result (task 6 of story
  E4-14, mb-studio's E4-40 record), from which E4-41's helpers place the
  caret and the selection without calling the engine again.

It returns a `MeasuredText`, `{ metrics, clusters, cells }` (decisions 19
and 23 of the E4 stories): `metrics` is the JSON of `TextMetrics`, each
line with its pieces; `clusters`, present only with `table: true`, holds
the editor's table's clusters as one `Float64Array` (see `table` below);
and `cells`, present only when a piece is in the built-in bitmap face,
holds those pieces' cells as one `Uint8Array` (see `bitmap` below).
Without either the result is `{ metrics }`. The inline host parses
`metrics` and, with the table, sets the parsed `table.clusters` to
`clusters`, and keeps `cells` beside the metrics for the canvas, never
copying either into objects (mb-studio's story E4-15). `metrics` is:

```json
{ "lines": [{ "start": 0, "end": 14, "baseline": 4000.0, "width": 29150.39,
  "pieces": [{ "start": 0, "end": 14, "x": 0.0, "width": 29150.39, "run": 0,
    "wordSpacing": 0.0, "hyphen": "\u2010" }] }],
  "height": 8000.0, "overflows": false }
```

- Offsets (`start`, `end`) count UTF-16 code units of the story laid out.
  Lengths are the layout's `f32` micrometres, each written as the shortest
  decimal that reads back as that `f32`: x from the content box's left
  edge, the line's alignment included, and a baseline below the content
  box's top. `height` is the story's height plus both insets, `overflows`
  whether a line is dropped, the story is shrunk or a kept line is wider
  than a frame that clips, and `scale` a shrink-to-fit frame's, from 1 to
  1000; `lines` are the lines the frame keeps (story E4-10).
- `pieces` are spike S2's piece mode, which the canvas draws one SVG
  `<text>` per piece in (E4-37) and from which the agent route builds its
  v5 text (E4-35): each line's clusters left to right, grouped while they
  have one run, either all have a glyph in the run's face or none has, and
  either all are control characters or none is. A ligature that spans two
  runs, such as "fi" whose `i` is of another colour, stays in the piece of
  its first character, which holds its glyph, so no piece starts inside a
  glyph; the second run's colour then starts after the ligature.
  A piece covers its characters as the text holds them, the line's
  trailing spaces and its soft hyphens (U+00AD) included; its `width`, from
  its first cluster's left edge to its last one's right edge, includes
  letter spacing, justification, the hyphen the line ends with, and those
  trailing spaces, which the line's `width` leaves out. `run` is the index in the story's `runs` of
  its run, absent when the story has no runs. `wordSpacing` is the extra
  advance justification gives each word separator of the line, the same on
  every piece of a line, 0 but on a justified line that is not its
  paragraph's last. `hyphen`, on the piece that ends at the soft hyphen its
  line wraps at and on no other, is what the line ends with there:
  `"\u2010"`, `"-"` in a face without U+2010, or `""` in a face with
  neither. `missing`, present and `true` only then, marks a piece whose
  characters its run's face has no glyph for, which the layout draws as the
  face's `.notdef` (decision 10): the canvas draws them in its fallback
  face, and the text inspector shows its notice (E4-37). `control`, present
  and `true` only then, marks a piece of control characters only
  (`char::is_control`: a tab, a vertical tab, U+0085 and the like), which
  is never `missing`: it takes the advance of the face's `.notdef`, and the
  scene draws nothing for it (story E4-12), so the canvas draws nothing
  there either.
- An underline, which the canvas draws for each piece of an underlined run,
  ends where its line's `width` ends, at `pieces[0].x + width`, as the scene
  ends it (story E4-12): the spaces a wrapped line ends with hang past the
  line and are not underlined, while the pieces' widths include them. A
  piece in the bitmap face carries its own underline instead (`bitmap`).
- `bitmap`, present only on a piece in the built-in bitmap face, is what the
  canvas draws its cells with, as the scene's `BitmapText` draws them (story
  E4-14 after decision 19 of the E4 stories; `layout::BitmapPiece`), so that
  the canvas shows the dots the label prints (mb-studio's story E4-37). Its
  cells are in the result's `cells`:

  ```json
  { "start": 4, "end": 7, "x": 12011.822, "width": 9008.867, "run": 1,
    "wordSpacing": 0.0,
    "bitmap": { "dot": 125.123, "scale": 3, "advance": 24, "slant": 213,
      "underline": 3, "x": 96, "baseline": 24, "first": 4, "count": 3 } }
  ```

  `dot` is the side of one dot in micrometres at `dpi`, to whole nanometres,
  the scene's `BitmapText.dot` (125.123 at 203 dpi), the size the canvas
  draws a dot at. `x` is the piece's x and `baseline` its line's baseline in
  whole dots of `dpi`, from the content box's left and top edges: the
  piece's `x` and the line's `baseline` lie on those dots, but in `f32`
  micrometres. Divided by `dot`, rounded to nanometres, they are not exact:
  a right-aligned `x` 300 mm out at 2400 dpi lands on the dot after its own;
  `Math.round(x * dpi / 25400)`, with the request's dpi, gives the dot.
  `scale` is the dots each of a cell's 8 by 8 bits covers, across and down,
  after shrink-to-fit; `advance` the dots from one cell's left edge to the
  next, `8 x scale` plus the run's letter spacing in dots, at least 1.
  `slant` is 213 for an italic run and 0 otherwise. `underline`, present
  only for an underlined run, is the rule's thickness in dots, from the
  baseline down, across every cell of the piece, its trailing spaces
  included, as the scene's rule. `first` and `count` give the piece's cells:
  cells `first` to `first + count - 1` of `cells`, one per cluster, left to
  right, that is its bytes `8 x first` to `8 x (first + count)`.

  Each cell in `cells` is eight bytes, the character's rows of bits, top
  first, the least significant bit of each leftmost (the scene's
  `BitmapCell.rows`). A character outside ASCII, which the face lacks and
  draws nothing for, is eight zeros, in a `missing` piece of its own. A
  space, a line feed and a tab light no bit. In a story without runs that
  wraps, one space stands for the white space between two words, one cell,
  though the piece's range covers all of it. The pieces' cells follow each
  other in the order of `lines` and of each line's `pieces`. So cell `i` of
  a piece has its top-left dot `x + i x advance` dots across and `baseline -
  8 x scale` down; the bit of column `c` of its row `r` (`(row >> c) & 1`)
  lights `scale` by `scale` dots from `c x scale` across and `r x scale`
  down from there, each row of dots `y` moved right by `(baseline - y) x
  slant / 1000` dots, rounded towards zero (every row is above the
  baseline); and the underline lights `underline` rows of dots from the
  baseline down, across `count x advance` dots from `x`.

  The dots count from the content box's top-left corner on the page's dots,
  and the frame's box on dots clips them: at its sides and top, and below
  but in `auto-height`. The scene places a box on the page's dots as v5 does
  (`scene::code::placement`): along each axis, a box from `start`
  micrometres and `len` micrometres long has `w = max(1, rha(len x dpi /
  25400))` dots and its centre on dot `c = rha((2 x start + len) x dpi /
  50800)`, and starts on dot `c - floor(w / 2)`, where `rha` rounds halves
  away from zero, which JavaScript's `Math.round` does not for a negative
  half (`Math.round(-2.5)` is -2). The content box, the frame's box less its
  inset on each side, is placed by the same rule from its own micrometres,
  not by moving the frame's box on dots by the inset. A rotated frame's
  boxes are placed so before its turn. The scene leaves out the cells that
  cannot show on the page: a cell whose `8 x scale` dots square, widened to
  the right by its slant, lies wholly outside the page's bleed box on dots,
  rounded outwards (`scene::bitmap`); the canvas may draw such cells off the
  page or leave them out too. The underlines stay. `tests/measure_text.rs`
  draws the pieces so and holds every frame with text in the face of the
  converted goldens to the dots of its scene's `BitmapText::rectangles`
  (`the_bitmap_pieces_draw_the_dots_of_the_scene`), the 3 that mix it with
  an outline face among them since story E4-51, and frames the corpus does
  not have: a right-aligned `x` 300 mm out at 2400 and 2364 dpi, a
  bottom-aligned `x` 300 mm down at 2400 dpi, underlined and slanted runs
  at scales 3 and 2 in two paragraphs, and frames with an inset that is not
  whole dots, whose content boxes it places by the formula above, each in
  the face alone and beside an outline face
  (`the_bitmap_pieces_draw_the_dots_of_the_scene_where_the_corpus_does_not_reach`).

  The cells cross as bytes beside the JSON, as the table's clusters do
  (decision 23), so that no keystroke writes or parses them as JSON (review
  of decision 19's change). In headless Chromium at 4x CPU throttling, a
  keystroke in a story of 1,005 characters in the face, its request written
  and its JSON parsed, takes 0.88 and 0.91 ms at the median in two sets of 6
  rounds (1.51 and 1.53 ms at the p95), where it took 1.40 and 1.50 ms (1.98
  and 2.56) with the cells in the JSON, and 0.72 and 0.74 ms (1.21 and 2.07)
  before the pieces carried cells. `bitmap` adds about 99 characters of JSON
  a piece, and `cells` 8 bytes a cell: the converted goldens' 36 frames in
  the face, 47 pieces and 327 cells, take 12,962 characters of JSON and
  2,616 bytes, where they took 8,316 characters without `bitmap` and 19,220
  with the cells in the JSON.
- `story`, only when the request has a `record`: the story laid out, filled
  with the record, which the offsets and `run` indices count in. Without a
  record they count in the request's story.
- `table`, only when the request asks for it: the editor's table of the
  lines the frame keeps, those of `lines`, in the same order, without its
  clusters, which cross beside the JSON.

  ```json
  { "lines": [{ "start": 0, "end": 7, "top": 0.0, "height": 4000.0,
      "baseline": 4000.0, "x": 0.0, "width": 13761.719, "paragraph": 0 }],
    "layouts": 2, "cached": 0 }
  ```

  Each of `lines` has its UTF-16 range, its trailing spaces included; the
  top and the height of its line box, from its baseline to the next line's;
  its baseline, as in `lines`; its x, its first cluster's left edge after
  alignment; its width, as in `lines`; and the index of its paragraph in
  the story, the text between line feeds. `layouts` and `cached` count the
  paragraphs this call laid out and took from the engine's cache, a
  shrink-to-fit search's included, so a keystroke that changes one
  paragraph of many lays out one. Lengths and coordinates are those of the
  pieces: x from the content box's left edge, y from its top, the frame's
  vertical alignment included.

  The table's clusters are the result's `clusters`, one `Float64Array`
  with six numbers a cluster, `[start, end, line, x, advance, flags, start,
  ...]` (decision 23 of the E4 stories; `MeasuredText::clusters` and
  `TABLE_CLUSTER_STRIDE` in Rust): the clusters of those lines, line by
  line, each line's in visual order (left to right), each a grapheme, with
  its UTF-16 range, the index of its line, its left edge, its advance
  (letter spacing and justification included, a ligature's advance shared
  evenly by its clusters) and its flags, a sum of bits: 1 right to left
  (the direction only, no bidi level, decision 11), 2 a space or a no-break
  space, 4 a word starts there, 8 the line wraps after it, 16 it continues
  a ligature, 32 its face lacks it, 64 a control character. With the
  fork's soft hyphen fix (story E4-01), a soft hyphen a line wraps at is a
  cluster of its own whose advance is the hyphen's width. Every number is
  exact: the offsets, the line and the flags are integers, and x and the
  advance are the layout's `f32` itself, where the JSON writes a length as
  the shortest decimal that reads back as the `f32`. A piece's `x` and a
  cluster's that are the same `f32` can therefore, as numbers, differ by
  at most half the `f32`'s last place: under 0.004 µm while |x| is below
  2^17 µm (about 131 mm). They are equal after `Math.fround`. The editor
  reads the array through named offsets (mb-studio's story E4-41), never
  building an object per cluster: the table is asked for on every
  keystroke, and as JSON objects its clusters cost about 1 to 1.8 ms at the
  median at 4x on S2's keystroke frame, 55 KB of JSON, where the array adds
  about 0.2 ms and 32 KB beside 4 KB of JSON (decision 23; 0.13 to 0.15 ms
  in the timings below).

  A story in the bitmap face alone is laid out on whole dots at `dpi` by
  v5's rules (story E4-11), not by the text engine, so its `layouts` and
  `cached` are 0, and each character of a line is one cluster, one cell
  wide, in the same `Float64Array`; the character a line wraps at is in no
  line, as in `lines`, and so in no cluster. A story in the face has one
  paragraph per line feed, with runs or without (decision 21 of the E4
  stories, story E4-51), so a line feed is no cluster. A tab in a story
  without runs is a cluster, flagged 2 (a space) in a frame that wraps,
  which breaks at it as at a space, and 0 in a frame that does not, which
  draws it as an empty cell; it is not a `control` piece. A story without
  runs and without a line feed is laid out dot for dot as v5 lays it out.
  A story that mixes the face with an outline face is laid out by the text
  engine (story E4-51), each character in the face a cluster of its own on
  whole dots.

It rejects with:

- `request.too_large` over the encoded input limit, and
  `request.invalid_json` for text that is not I-JSON, is not an object,
  lacks `frame`, `story` or `fonts`, has another member at the top, or
  whose `record` (an object of strings), `locale`, `currentDate` (strings),
  `scale` (an integer) or `table` (a boolean) has another type or is
  `null`;
- `document.invalid`, with `details.field` a JSON pointer into the request
  such as `/story/runs` or `/dpi`, for a part that fails its schema
  definition (`textFrame`, `story`, the document's `fonts`, `path`,
  `data.derived`, and the profile's `dpi`), for rule 4 on the story and its
  reserved `frames` (`model::check_story`), and for a reference inside the
  request that does not resolve: `frame.story` is not `story.id`, a font id
  given twice, a font the story names is not in `fonts`, `frame.path`
  without `path` or naming another id, or a `builtin` font without `dpi`;
- the `template.*` codes for the story's `{{...}}` expressions, at
  `/story/text`: `template.unclosed` for an unclosed `{{`,
  `template.unknown_transform`, and with a record what `evaluate` gives for
  the same text, such as `template.unknown_field`, or for a derived column
  at `/derived/<i>/expression`; the canvas then lays the story out as
  written, as mb-studio's canvas falls back today;
- the layout's own refusals of a valid request: `resource.missing` for a
  font whose bytes the inline store lacks, `layout.font_unreadable` for
  bytes that are not a TrueType, OpenType, WOFF or WOFF2 face and
  `layout.font_too_large` for a WOFF or WOFF2 face that unwraps past the
  50 MiB of a resource, each at `/fonts/<i>/source/resource`; and
  `layout.out_of_range` at `/scale` for a fixed scale outside 1 to 1000 on
  a shrink-to-fit frame. A story in the bitmap face is laid out at `dpi`,
  alone (story E4-11) or beside an outline face (story E4-51). The
  layout's other codes, `layout.unknown_font`, `layout.story_runs`,
  `resource.hash_mismatch` and `layout.bitmap_no_dpi`, are refused by the
  request's checks first, as validation refuses such a document and a
  `builtin` font without `dpi` is refused above, and would be
  `document.invalid`, the last at `/dpi` (`src/text.rs`, `LAYOUT_ERRORS`).

`fixtures/engine-errors.json` holds a case for each, its fonts put into the
store first (a case's `puts`), and `fixtures/engine-text.json` what
`measureText` returns natively for E4-10's 20 fixture frames and for a
missing character, soft hyphens, a justified paragraph, a record with
derived columns, a fixed scale, a tab, a ligature across two runs and the
editor's table, twice, the second from the cache, and once more for a
story in the bitmap face, then a story with italic, underlined and spaced
runs in the bitmap face, and the editor's table of a right-to-left word
the face lacks, whose clusters cross flagged right to left and missing (1
and 32), which the Node and Chromium runs hold the module to and
mb-studio's inline host can hold itself to (story E4-15). Each result is
`metrics` parsed, with a table's clusters listed in it as objects
(`start`, `end`, `line`, `x`, `advance`, `flags`) and each bitmap piece's
cells as its `bitmap`'s `cells`, arrays of eight rows: the runs check that
the JSON holds neither, and compare the `Float64Array` with the clusters
number by number, the lengths after `Math.fround`, and the `Uint8Array`
with the cells byte by byte, as the native test compares what
`measure_text` returns. `tests/measure_text.rs` holds each fixture frame
to the `TextMetrics` that E4-10's `layouts.json` records, and each text
frame of the converted goldens to what `layout_frame` gives the frame in
its document, filled with its preview record: of their 40 text frames, the
one in the corpus's stand-in face, which the layout reads since story
E4-12, the 36 in the bitmap face alone, which it lays out at the
request's dpi since story E4-11, and the 3 that mix the bitmap face with an
outline face, which it lays out since story E4-51, give their lines.

The module keeps one text engine (`layout::TextEngine`) for its instance
beside its store: the faces it has read, by the SHA-256 of their resource,
and its bounded caches of paragraph layouts and of what shrink-to-fit
searches measured, so a keystroke lays out only the paragraph it changes
and a frame measured again lays out nothing. A face is a copy of its
resource's bytes, outside the store's 256 MiB ceiling, so `retainResources`
drops from the engine each face whose resource it drops from the store
(`TextEngine::retain_faces`); a frame that names it is then
`resource.missing`, and once the resource is put back the engine reads the
face again and lays the frame out as before.

`scripts/perf_measure_text.mjs` times `measureText` in headless Chromium at
4x CPU throttling, as spike S2 timed its layouts, with
`crates/mb-studio-wasm/perf-measure-text.html`: S2's 200 frames as
requests (font 0 and 1 DejaVu Sans Book and Bold), the 155 that do not
shrink measured first, then each of S2's 30 keystroke states once after a
frame, then each of the 45 shrink-to-fit frames searched once without a
fixed scale. Over 10 page loads of the package's module (Chrome for
Testing 147, on a desktop CPU of 2023), a keystroke's call took 1.57 ms at
the median and 2.20 ms at the p95 (2.27 ms with the request written and
the result read), under the 6 ms of a keystroke, and a search 0.46 ms at
the median and 1.07 ms at the p95 (1.12 ms with the JSON), the slowest 2.29
ms, so decision 15's closed-form first probe is not needed. Measured again,
from the engine's caches, they took 0.71 ms and 0.59 ms at the p95. A
second set of 10 loads gave 2.56 ms and 1.67 ms. With control pieces and
story E4-12 merged, on the same machine loaded by other builds (a load
average of about 20), 10 loads of the call without the table gave 3.43 ms
and 2.22 ms at the p95, and runs alternating with the earlier build under
the same load gave the same times.

Since decision 23 of the E4 stories, the script also times a keystroke's
call with the editor's table (`table: true`; `?table=1` on the page): each
round loads the page without the table and then with it, the order
swapped every other round. With story E4-11 merged, on the same machine
at a load average falling from 11 to 3, two sets of 10 rounds gave the
call with the table, the request written, the clusters taken and the
result read, 1.95 and 1.94 ms at the median and 2.70 and 2.64 ms at the
p95, under the 6 ms of a keystroke, against 1.80 and 1.81 ms and 2.46 and
2.39 ms without it. The medians differ by 0.15 and 0.13 ms, each round's
by -0.03 to +0.31 ms. Measured again, from the engine's cache, the call
took 0.28 and 0.37 ms at the median with the table and 0.14 and 0.17 ms
without it. With the table a keystroke's result is 4,052 characters of
JSON and a 32,424-byte array, without it 2,440 characters. Three earlier
sets, at load averages of 6 to 30, gave 5.36, 11.65 and 4.19 ms at the
p95 with the table, the second while the call without it took 4.92 ms at
the p95, and medians that differ by 0.25, 0.16 and 0.24 ms. CI does not
run it: its times depend on the machine.

## What crosses as bytes

Following section 8.3 of the
[architecture review plan](https://github.com/MakersBrain/mb-studio/blob/main/docs/label-printing-editor-architecture-plan.md#83-binary-boundaries),
bulk data crosses as `Uint8Array`, transferred between the page and the
worker, and never as JSON arrays of numbers. The document structure and the
small requests and results cross as JSON text into WASM, and as plain objects
(structured clone) between the page and the worker.

| Bytes | Direction | Today |
| --- | --- | --- |
| a resource (`putResource`) | page to both hosts | inline base64 in the document JSON |
| the document file (`validate`) | page to worker | `validate` takes it as `Uint8Array` since story E2-40; `validateDocument` takes a JSON string |
| a rendered page (`renderPage`, `PrinterPage`) | worker to page, page to printer module | `renderPage`'s RGBA pixels are a `Uint8Array` since story E3-04; PNG bytes, or the grey pixels of the PDF module's `normalizePdf`, already a `Uint8Array`; the packed mono page of `renderMonoPage` and `plan` is already `Uint8Array` |
| an export (`export`) | worker to page | already `Uint8Array` |
| the editor's table (`measureText`) | engine to page, inline | its clusters a `Float64Array` beside the JSON since decision 23 of the E4 stories |
| the cells of the bitmap face (`measureText`) | engine to page, inline | a `Uint8Array` beside the JSON, eight bytes a cell, since decision 19's change was reviewed (story E4-14) |
| a PDF to import, and the imported resources (`importPdf`, `importLaPoste`) | page to worker, worker to page | in: `Uint8Array`; out: since story E3-05, each imported PNG as a `Uint8Array` beside its JSON metadata; the grey pixels of `normalizePdf` and `extractLaPostePdf` are already a `Uint8Array` (story E2-38) |
| status frames (`parseStatus`) | page to printer module | Brother: `Uint8Array`; Phomemo: a JSON array of arrays (`parsePhomemoStatus`); `parseStatus` already takes `Uint8Array`s |
| plan writes (`plan`) | printer module to page | JSON arrays of numbers |

The sender of a worker message transfers the buffer of every `Uint8Array` it
gives up (`postMessage(message, transfer)`); the type `IsStructuredClone` in
`engine.ts` and its type test check that every message is structured-clone
data. The `EngineCall` options of a method, an `AbortSignal` and a progress
callback, stay on the page: the envelope carries `cancel` and `progress`
messages instead. A call in the worker can only stop between WASM calls, so E2
splits long calls (an export per batch of records, for example) or passes a
cancellation check into Rust, as `executePlan` takes an `AbortSignal` today.

## Errors

Every export that can fail returns `Result<_, JsValue>` whose error is the
wire error of section 8.2 of the architecture review plan, built by the
bindings as a plain object:

```json
{ "version": 1, "code": "document.reference", "message": "A reference names nothing of the kind it must name.", "details": { "page": 0, "field": "/pages/0/elements/3/resource" } }
```

`EngineError` and `isEngineError` in `engine.ts` are its TypeScript type and
guard: version 1, no other key, a dotted lower-case code of at most 64
characters, a message of at most 1,024, and details limited to `item`, `page`
and `action` (non-negative integers) and `field` (a JSON pointer of at most
256 characters), to which `render.qr_too_small` adds `dots` (story E3-02)
and `print.too_large` adds `limit` (`"request"` or `"document"`), `bytes`
and `limitBytes` (non-negative integers, story E3-06); `pdf.too_large`
adds `limit` `"memory"` or `"time"` for a PDF that runs out of the PDF
module's memory or of its time (story E3-51, "The PDF module's bounds").
`mb_studio_render::model::ModelError`, which E1-05 adds, has this shape
(`code`, a fixed `message`, `details.page` and `details.field`). The page
reports a value that fails the guard as an unknown error and never shows or
logs it as is.

Since story E2-36, every export of the Studio module rejects so, and so do
the PDF module's from story E2-38 on: before it,
five functions returned structured errors (`materializeRecord`,
`planZoneBatch`, `materializeZoneBatch`, `planSheet`, `buildSheetPdf`), with
keys the guard refuses, and the others threw the Rust error's text, which can
hold document data. The functions of `mb-studio-wasm` return a `StudioError`
(`src/error.rs`): an `ErrorCode`, its fixed English message, `ErrorDetails`,
and the text the function returned before, which never leaves WebAssembly.
The message is the same for every error of a code and holds no value from
the request; `details` holds only indices and a JSON pointer built from
indices (`/elements/3`). `buildInfo` does not fail, and `validateDocument`
fails only with `resource.missing` (story E2-35): it returns the document's
faults as its result, an array of the validation's texts, until E3 moves the
editor to the v6 `validate` (story E2-40, "Validation" above), which returns
them as `EngineError`s.

`fixtures/engine-errors.json` holds every code of the Studio module with its
message, the host codes below with theirs (`hostCodes`, which mb-studio's
tests check its hosts and store against), and cases: each a request to an
export, the wire error the export rejects with and the text it threw before
(for `request.empty_batch`, a text of its own). `tests/engine_errors.rs` runs
every case natively and checks that every code has a case, that no text stands
for two codes and that no error holds the marker the requests carry;
`wasm-node-equivalence.cjs` and `browser-equivalence.html` run every case in
Node and Chromium, the cases of `normalizePdf` and `extractLaPostePdf`, and
of `importPdf` and `importLaPoste` (story E3-05), in the PDF module (story
E2-38). The case of `render.qr_too_small`, a refusal of
the v6 projection, ran natively only until story E3-04 gave it to
`renderPage`. `print.too_large` has two cases, one of each limit, which
`projectForPrint` gives (story E3-06). mb-printer-sdk's
`fixtures/printer-errors.json` (story E2-37) has the same form for the printer
module. The codes:

| Area | Codes |
| --- | --- |
| request | `request.too_large`, `request.invalid_json`, `request.empty_batch` (a batch PDF of no label), `request.too_many_documents` (more batch PDF labels, records or sheet labels than one call takes) |
| document | `document.invalid`, `document.limit_exceeded` |
| render and export | `render.too_large`, `render.resource`, `render.barcode`, `render.qr`, `render.qr_too_small` (story E3-02: a QR code fitted to its box in fewer printer dots than it has modules; `details.field`, the element, such as `/pages/0/elements/3`, and `details.dots`, the dots it needs, for the `{dots}` of its message), `render.font`, `render.unsupported` (story E3-21: a valid document the v5 code cannot draw yet; `details.field`, the element or the page's `background`) |
| templates | `template.unclosed`, `template.unknown_field`, `template.unknown_transform`, `template.too_large`, `template.invalid_value` |
| records and zone batches | `materialize.invalid_document`, `materialize.template` (`details.field`, the element), `materialize.limit_exceeded`, `batch.no_zones`, `batch.duplicate_zone` and `batch.unknown_zone` (`details.item`, the zone selection) |
| label sheets | `sheet.invalid_dpi`, `sheet.empty_job`, `sheet.empty_layout`, `sheet.invalid_layout_id`, `sheet.invalid_paper`, `sheet.invalid_grid`, `sheet.slot_outside_paper`, `sheet.overlapping_slots`, `sheet.invalid_first_slot`, `sheet.label_size_mismatch` (`details.item`), `sheet.raster_too_large`, `sheet.limit_exceeded`, `sheet.geometry_overflow`, `sheet.invalid_document` and `sheet.render_failed` (`details.item`, the label) |
| PDF import | `pdf.too_large` (`details.page` when `importPdf`'s page is larger than a v6 page), `pdf.encrypted`, `pdf.invalid`, `pdf.empty` |
| La Poste | `laposte.unknown_format`, `laposte.not_a4` (`details.page`), `laposte.no_stamps` |
| print form until C2 (E3-06) | `print.too_large` (`details.limit`, `"request"` or `"document"`, `details.bytes`, the size, and `details.limitBytes`, the limit, in bytes of JSON; `details.item`, the document, for the document limit; its message holds `{service}`, which the host replaces with the name of the service it sends the job to) |
| resource store (E2-35) | `resource.missing` (`details.field`, the field that stands for the bytes: the empty `dataBase64` in the request, such as `/1/resources/0/dataBase64` in a batch, or the hash that names a font in a `measureText` request, `/fonts/<i>/source/resource`), `resource.hash_mismatch`, `resource.too_large` and `resource.store_full` (`putResource`; the last since story E2-47) |
| export (E3-05) | `export.unsupported`: an `exportDocument` to `cut`, until E6b (`svg` until story E4-29); and the notices `export.font_outlined` and `export.font_unembeddable` (story E4-24), which an export returns beside its file and never throws ("The v6 outputs") |
| text layout (E4-14) | `layout.font_unreadable` and `layout.font_too_large` (`details.field`, `/fonts/<i>/source/resource`), `layout.out_of_range` (`/scale`), from `measureText` ("Synchronous calls on the inline host") |

The materialization, zone batch and sheet codes are those the five structured
functions returned before. Three sheet codes that no request could reach
(`sheet.output_too_large`, `sheet.raster_failed` and `sheet.export_failed`)
now read as `sheet.raster_too_large`, and the two codes of results that cannot
fail to serialise (`request.encode_failed` and `internal.serialization`) as
the output over the limits of the call (`materialize.limit_exceeded`,
`sheet.limit_exceeded`); in the same way an export's raster or output over
the limits is `render.too_large`. `pdf.too_large` is the PDF import's own: a
PDF over its pixel limits (the PDF module's results are no longer JSON, so no
output limit applies to them, story E2-38).
`renderBatchPdf` threw one text for a batch of no label and for one over the
limits; the first is now `request.empty_batch` and the second
`request.too_many_documents`.

The hosts and the store add codes of their own, which no export returns:

| Code | Message | Who |
| --- | --- | --- |
| `engine.cancelled` | The call was cancelled. | the worker host, for a call whose `AbortSignal` fired (mb-studio `engine/host.ts`, E2-25) |
| `engine.unknown` | The engine failed with an error it did not describe. | the hosts, for any thrown or received value that is not an `EngineError` (E2-25) |
| `engine.crashed` | The label engine stopped. Try again. | the page, for every call pending in a worker that stopped (E2-32) |

These three are the fixture's `hostCodes`. The worker's own resource store
in mb-studio (E2-31) also rejects with `resource.missing`, with the module's
message, "A resource the call refers to is not in the label engine.", and the
`field` of the data it lacks in the call's arguments; it was a host code
until E2-35 gave the module the three resource codes, with these messages:

| Code | Message |
| --- | --- |
| `resource.missing` | A resource the call refers to is not in the label engine. |
| `resource.hash_mismatch` | The resource's bytes do not have the SHA-256 the call gives. |
| `resource.too_large` | The resource is larger than the label engine stores. |

Story E2-47 added `resource.store_full`, "The label engine has no room for
more images or fonts.", the fixture's fixed sentence. The editor shows no
text of its own for it: its worker writes a refused resource's data into each
call that needs it, so the call's outcome does not change.

Story E3-06 added `print.too_large`, index 49 of the fixture's codes,
story E3-05 `export.unsupported`, "This export format is not available
yet.", index 50, and story E3-21 `render.unsupported`, index 51. Story
E4-14 added the codes of the text layout (story E4-09) that a valid
`measureText` request can reach beside `resource.missing`, after it. It
added a fourth, `layout.bitmap_pending` at index 55, for a story that
mixed the bitmap face with an outline face, which story E4-51 removed
when it laid such a story out:

| Index | Code | Message | `details.field` |
| --- | --- | --- | --- |
| 52 | `layout.font_unreadable` | A font of this text is not a TrueType, OpenType, WOFF or WOFF2 font. | `/fonts/<i>/source/resource` |
| 53 | `layout.font_too_large` | A font of this text is larger than the label engine accepts. | `/fonts/<i>/source/resource` |
| 54 | `layout.out_of_range` | The text's shrink-to-fit scale is out of range. | `/scale` |

mb-studio's `STUDIO_ERROR_CODES` follows in the story that pins this
release.

## Open for E2 and E4

- **Raster hints.** An image's `rasterHint` (`dither`, `threshold`,
  `invert`) overrides the profile's `raster` for that image, but `prepare`
  and `plan` take one setting per call, so the hint cannot reach the
  dithering in `mb-printer-core`. The fuller fix is an optional list of
  regions on grey and RGBA `PrinterPage`s, each with its own setting, which
  the render module fills from the scene.
- **`measureText` per keystroke.** Settled by mb-studio's story E2-41: it
  takes one frame's request, not the document ("Synchronous calls on the
  inline host"), and exported by story E4-14, whose result adds each line's
  pieces and, with a record, the story laid out. `engine.ts` follows in
  mb-studio's E4-15: `TextLine` gains `pieces` (`TextPiece`: `start`,
  `end`, `x`, `width`, `run?`, `wordSpacing`, `hyphen?`, `missing?`,
  `control?` and `bitmap?`, the last a `BitmapPiece`: `dot`, `scale`,
  `advance`, `slant`, `underline?`, `x`, `baseline`, `first` and
  `count`), `TextMetrics` gains `story?` and `table?` (`TextTable`:
  `lines`, objects with `start`, `end`, `top`, `height`, `baseline`, `x`,
  `width` and `paragraph`; `clusters`, a `Float64Array`; `layouts` and
  `cached`), with constants that name the six offsets of a cluster, the
  stride of 6 and the flag bits (decision 23 of the E4 stories), and
  `TextFrameRequest` gains `scale?` and `table?`. The inline host builds
  `TextMetrics` from the export's `{ metrics, clusters, cells }`, the
  cells, eight bytes each, a `Uint8Array` beside it.
- **Faces in the inline engine.** The module's text engine keeps a copy of
  each face it has read, outside the store's ceiling, until
  `retainResources` drops the face's resource from the store, which drops
  the face too (story E4-14). Between two such calls the faces of the open
  documents count twice, once in the store and once in the engine.
- **The canvas's record for `measureText`.** `measureText` evaluates
  `derived` strictly, as `materialize` does for a print: a derived column
  that does not evaluate refuses the call with its `template.*` code. The
  canvas reads its record leniently (`currentResolvedRecord`, story E3-04),
  a broken column showing its error text, so it passes `measureText` the
  record it has already resolved, derived columns included, and no
  `derived` (story E4-15).
- **Printing on the page.** Settled by mb-studio's story E2-45a: `prepare`
  and `plan` run in the engine worker beside the Studio module, and only
  `execute` and the other printer calls stay on the page (`Engine.planPrint`,
  "PrinterClient").
- **Error fixtures.** As section 8.2 of the architecture review plan asks,
  contract fixtures cover every error code the exports return: the Studio
  module's since story E2-36 (`fixtures/engine-errors.json`, "Errors"
  above), the printer module's in story E2-37.
- **`EvaluationContext`.** `engine.ts` takes it from mb-studio's
  `core/template/evaluate.ts`, the TypeScript evaluator that E3 deletes; the
  type moves before that file goes.
- **PDF decompression.** Settled by story E3-51: hayro bounds neither the
  bytes a stream inflates to nor the dimensions of an image a page embeds,
  so the PDF module's memory is capped at 512 MiB and each call runs in a
  worker of its own within a time limit, answering `pdf.too_large` with
  `details.limit` `"memory"` or `"time"` ("The PDF module's bounds"). In
  E3-05's review a PDF of 3 to 6 KB made the module trap at about 2 GB, in
  some 3.5 s; each is now refused within 0.7 s. The universal editor plan's
  X6 holds for PDFs as a bound on what reading one costs, not as a check
  before anything is inflated.

## Today's functions

Each of the 33 functions that `crates/mb-printer-wasm/src/wasm/bindings.rs`
exports today (`executePlan` at line 591), in the order of that file, and the
methods that replace it. A row whose last column starts with **Dropped:** or
**Stays outside:** gives the reason. 32 of the 33 wrap a plain function of
`crates/mb-printer-wasm/src/lib.rs`; `executePlan` calls
`mb_printer_executor` itself. The editor calls 21 of them through
`PrinterSdkWasm` (mb-studio `packages/studio-editor/src/engine/printer-sdk-adapter.ts:43`).
"Equivalence" is the SDK's `wasm-node-equivalence.cjs` and
`browser-equivalence.html`, which CI runs; "wasm-smoke" is mb-studio's
`tests/fixtures/wasm-smoke.cjs`, run by its browser suite.

| Function | Called today by | Becomes |
| --- | --- | --- |
| `validateDocument` | editor | `Engine.validate` |
| `printerCapabilities` | editor | `PrinterClient.definitions` |
| `buildInfo` | editor | `Engine.buildInfo` and `PrinterClient.buildInfo`, one per module |
| `evaluateTemplate` | equivalence | `Engine.evaluate`, with a context of the record only |
| `evaluateTemplateContext` | equivalence | `Engine.evaluate`; the editor evaluates in TypeScript today (`core/template/evaluate.ts`), which E3 deletes |
| `materializeRecord` | editor | `Engine.materialize` |
| `planZoneBatch` | editor | `Engine.planZoneBatch` |
| `materializeZoneBatch` | editor | `Engine.materializeZoneBatch` |
| `extractLaPoste` | nobody | **Dropped:** no repository calls it; `Engine.importLaPoste` reads the PDF itself, as `extractLaPostePdf` does |
| `protocolPlan` | equivalence | `PrinterClient.plan` with one mono page, without today's fixed 62 x 29 mm Brother media |
| `renderPacked` | equivalence, wasm-smoke | `Engine.renderPage`, then `PrinterClient.prepare` for the packed dots |
| `renderPng` | editor | `Engine.renderPage` for previews and `Engine.export` with format `png` |
| `measureDocument` | editor | `Engine.measure`, which fit-content continuous labels use |
| `renderPdf` | equivalence, wasm-smoke | `Engine.export` with format `pdf` and one page |
| `renderBatchPdf` | editor | `Engine.export` with format `pdf` and records |
| `planSheet` | editor | `Engine.planSheet` |
| `buildSheetPdf` | editor | `Engine.export` with format `pdf` and a `label-sheet` profile |
| `normalizePdf` | editor | `Engine.importPdf` |
| `extractLaPostePdf` | editor | `Engine.importLaPoste` |
| `mediaPresets` | editor | `PrinterClient.mediaPresets` |
| `matchMedia` | editor | `PrinterClient.matchMedia` |
| `statusPlan` | editor | `PrinterClient.statusPlan` |
| `parsePhomemoStatus` | editor | `PrinterClient.parseStatus` |
| `parseBrotherStatus` | editor | `PrinterClient.parseStatus` |
| `decodeIpp` | SDK adapters | **Stays outside:** the IPP codec of `@makersbrain/printer-sdk/adapters` (`browser-adapters.ts`), which no Studio code calls; it stays in `mb-printer-wasm` |
| `encodeIpp` | SDK adapters | **Stays outside:** the IPP codec of `@makersbrain/printer-sdk/adapters`, as `decodeIpp` |
| `renderProtocolPlan` | equivalence | `Engine.renderPage`, then `PrinterClient.plan` |
| `renderProtocolPlanWithOptions` | editor | `Engine.renderPage`, then `PrinterClient.plan` |
| `renderProtocolBatchPlanWithOptions` | editor | `Engine.renderPage` for each page, then one `PrinterClient.plan` |
| `renderMonoPage` | equivalence; the editor from E2-10 | `Engine.renderPage`, which E3 makes of it for v6 |
| `plan` | equivalence; the editor from E2-10 | `PrinterClient.plan` |
| `parseStatus` | equivalence; the editor from E2-18 | `PrinterClient.parseStatus` |
| `executePlan` | editor | `PrinterClient.execute` |

### Removed in E2

Functions that `bindings.rs` exported before E2 and no longer does:

- `importV3`, removed by story E2-03 with `mb_printer_core::importer` and the
  v3 fixtures: decision D6 replaces the v3 and v5 imports with the one-time
  converter, the editor no longer calls it, and phase 2 leaves `import_v3`
  out of both repositories (plan 8, phase 2).

## The Studio module's functions

Each of the 31 functions that `crates/mb-studio-wasm/src/wasm/bindings.rs`
exports (story E2-12; `putResource` since story E2-35, `validate` since
story E2-40, `retainResources` since story E2-47, the seven v6 functions
since story E3-04, `projectForPrint` since story E3-06, the three v6 output
functions since story E3-05, `measureText` since story E4-14), in the order
of that file, and the `Engine`
methods that
replace it or that it is. `normalizePdf` and
`extractLaPostePdf` moved to the PDF module (story E2-38, below). Fifteen
are the Studio functions of the table above,
under the same names, with the same results, and `evaluate` (story E2-39), in
the package `@makersbrain/studio-sdk`, whose `buildInfo` names
`mb-studio-wasm` and has no `protocolSourceCommit`. They threw the same error
texts until story E2-36, which gave them the wire errors of "Errors" above.
Each that reads a document also reads resources from the module's store and
may reject with `resource.missing` ("Resource store" above). `putResource`,
`retainResources` and `validate` are new: the printer module never had a
store or a v6 validation. So are the seven v6 functions of story E3-04
("The v6 functions" above), which are the `Engine` methods themselves, and
`projectForPrint` (story E3-06, "The print form until C2" above), which C2
deletes, the three of story E3-05 ("The v6 outputs" above), and
`measureText` (story E4-14, "Synchronous calls on the inline host" above).
`renderMonoPage` returns the `MonoPage` that the printer module's `plan`
takes, and `measureText` a `MeasuredText`, the JSON of `TextMetrics` with
the editor's table's clusters beside it as a `Float64Array` (decision 23 of
the E4 stories) and the bitmap face's cells as a `Uint8Array`.
`extractLaPoste` is not carried over: nobody calls it. Story E2-22
removed these functions and the `studio` feature from the printer module,
which exports the 11 printer functions of the table above and
`parseBrotherStatus` and `parsePhomemoStatus`, which the editor ships from
story E2-18 on.

| Function | Becomes |
| --- | --- |
| `validateDocument` | `Engine.validate` |
| `putResource` | `Engine.putResource` |
| `retainResources` | `Engine.retainResources` |
| `validate` | `Engine.validate`, which the worker host calls |
| `buildInfo` | `Engine.buildInfo` |
| `evaluateTemplate` | `Engine.evaluate`, with a context of the record only |
| `evaluateTemplateContext` | `Engine.evaluate` |
| `evaluate` | `Engine.evaluate`, which the inline host calls |
| `materializeRecord` | `Engine.materialize` |
| `planZoneBatch` | `Engine.planZoneBatch` |
| `materializeZoneBatch` | `Engine.materializeZoneBatch` |
| `renderPacked` | `Engine.renderPage` |
| `renderPng` | `Engine.renderPage` for previews and `Engine.export` with format `png` |
| `measureDocument` | `Engine.measure` |
| `renderPdf` | `Engine.export` with format `pdf` and one page |
| `renderBatchPdf` | `Engine.export` with format `pdf` and records |
| `planSheet` | `Engine.planSheet` |
| `buildSheetPdf` | `Engine.export` with format `pdf` and a `label-sheet` profile |
| `renderMonoPage` | `Engine.renderPage`, which E3 makes of it for v6; for `Engine.planPrint`, `renderMonoPageV6` on v6 (story E3-05) |
| `renderPage` | `Engine.renderPage` (story E3-04) |
| `measure` | `Engine.measure` (story E3-04) |
| `materialize` | `Engine.materialize` (story E3-04) |
| `planZoneBatchV6` | `Engine.planZoneBatch` (story E3-04) |
| `materializeZoneBatchV6` | `Engine.materializeZoneBatch` (story E3-04) |
| `fields` | `Engine.fields`, which the inline host calls, and the worker for a page without one (story E3-04) |
| `resolveRecord` | `Engine.resolveRecord`, as `fields` (story E3-04) |
| `projectForPrint` | `Engine.projectForPrint` until C2, which deletes both (story E3-06) |
| `exportDocument` | `Engine.export` (story E3-05) |
| `planSheetV6` | `Engine.planSheet` (story E3-05) |
| `renderMonoPageV6` | `Engine.planPrint`, which renders each page with it (story E3-05) |
| `measureText` | `Engine.measureText`, which the inline host calls (story E4-14) |

## The PDF module's functions

Each of the 4 functions that `crates/mb-studio-wasm/src/wasm/pdf_bindings.rs`
exports (story E2-38), in the order of that file, and the `Engine` methods
that replace it or that it is. The PDF module is `mb-studio-wasm` built from its
`import-pdf` feature without its default `studio` feature, the package exports
`@makersbrain/studio-sdk/pdf/web` and `/pdf/node` (`pkg/web/mb_studio_pdf.js`
and `mb_studio_pdf_bg.wasm`, and `pkg/node/mb_studio_pdf.cjs`), which
`@makersbrain/studio-sdk/pdf` wraps, each call in a worker of its own, since
story E3-51 ("The PDF module's bounds"). It holds the PDF
reader, hayro, which the Studio module no longer holds, and exports nothing of
the Studio module, not even `buildInfo`: the editor's engine worker fetches it
when the user first imports a PDF or a La Poste sheet. The two functions were
the Studio module's, under the same names, with the same parameters, and
throw the wire errors of "Errors" above, as the Studio module's exports do
(`request.too_large`, and the PDF import and La Poste codes); the PDF module's
types declare `StudioError` too. Each now returns an array of objects instead
of JSON text, with the same fields and the grey pixels as a `Uint8Array`
instead of an array of numbers (`PdfPage` and `LaPosteStamp` in the package's
types). The import keeps
the pixel limits it had, a quarter of the output limit per page and in all.
Story E3-05 adds `importPdf` and `importLaPoste`, the two `Engine` methods
themselves ("The v6 imports" above), whose results are `ImportedContent`
and `ImportedStamp` in the package's types; the editor moves to them and
then drops the first two.

| Function | Becomes |
| --- | --- |
| `normalizePdf` | `Engine.importPdf` |
| `extractLaPostePdf` | `Engine.importLaPoste` |
| `importPdf` | `Engine.importPdf` (story E3-05) |
| `importLaPoste` | `Engine.importLaPoste` (story E3-05) |
