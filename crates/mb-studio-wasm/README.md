<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# @makersbrain/studio-sdk

Deterministic browser and Node bindings for Makers' Brain v4 and v5 label
documents: validation, templates, records and zone batches, rendering,
measurement, PNG and PDF export, label sheets, PDF import and La Poste stamps.
The npm package is built from the Rust crate `mb-studio-wasm`, which wraps the
v5 code and the v6 validation of `mb-studio-render`, into two WebAssembly
modules: the Studio module, and the PDF module of PDF import and La Poste
stamps (story E2-38), which holds the PDF reader and is loaded only where a
PDF is imported.

These are the Studio functions of `@makersbrain/printer-sdk`, under the same
names and with the same results (story E2-12). The printer
package of mb-printer-sdk keeps them until story E2-22; built without its
default `studio` feature it holds only the printer functions. The two packages
never depend on each other.

Browser applications use the web export and initialise its WASM module:

```js
import init, { validateDocument, renderPacked } from "@makersbrain/studio-sdk/web";
await init();
const errors = JSON.parse(validateDocument(documentJson));
const bytes = renderPacked(documentJson);
```

CommonJS Node applications use the synchronous Node export:

```js
const sdk = require("@makersbrain/studio-sdk/node");
const errors = JSON.parse(sdk.validateDocument(documentJson));
```

## Exports

The Studio module (`@makersbrain/studio-sdk`, `/web` and `/node`) exports
`validateDocument`, `validate`, `evaluate`, `evaluateTemplate`,
`evaluateTemplateContext`, `materializeRecord`, `planZoneBatch`,
`materializeZoneBatch`, `renderPacked`, `renderPng`, `measureDocument`,
`renderPdf`, `renderBatchPdf`, `planSheet`, `buildSheetPdf`, `renderMonoPage`,
`buildInfo`, `putResource` and `retainResources`, and the functions of v6
documents, `renderPage`, `measure`, `materialize`, `planZoneBatchV6`,
`materializeZoneBatchV6`, `fields` and `resolveRecord`, and
`projectForPrint` until C2. The PDF
module (`@makersbrain/studio-sdk/pdf`, `/pdf/web` and `/pdf/node`) exports
`normalizePdf` and `extractLaPostePdf`, and their v6 forms `importPdf` and
`importLaPoste`. `docs/engine-api.md` maps each to the `Engine` method that
replaces it.

`@makersbrain/studio-sdk/pdf` runs each call of the PDF module in a worker
of its own, a module worker in a browser and a worker thread in Node, in an
instance of its own that it terminates once the call is answered (story
E3-51). The module's memory cannot grow past 512 MiB (`PDF_MEMORY_BYTES`),
and a call has 32 s (`PDF_TIME_MS`): a PDF that needs more rejects with
`pdf.too_large` and `details.limit` `"memory"` or `"time"`, and the next
call starts clean. A call copies its PDF bytes when it is made, so a
subarray costs its own bytes alone, and refuses more than 16 MiB
(`PDF_INPUT_BYTES`) at once with `request.too_large`. Each function returns
a promise, and takes an `AbortSignal` that cancels the call:

```js
import { normalizePdf } from "@makersbrain/studio-sdk/pdf";
const [page] = await normalizePdf(pdfBytes, 203, true, { signal });
```

In Node the export is an ES module (`pkg/node/pdf.mjs`): CommonJS code
loads it with `await import()`, or with `require` from Node 20.19 and 22.12.
Calls run one at a time. `createPdfImporter({module, startWorker, timeMs})`
gives an importer of its own, for a host that compiles the module itself or
whose bundler must see the worker it starts:

```js
import { createPdfImporter } from "@makersbrain/studio-sdk/pdf";
const pdf = createPdfImporter({
  module: await WebAssembly.compileStreaming(fetch(pdfModuleUrl)),
  // pdfWorkerUrl: where the host serves `@makersbrain/studio-sdk/pdf/worker`
  // (pkg/web/pdf_worker.js, beside the files it imports), or its bundler's
  // worker chunk of it.
  startWorker: () => new Worker(pdfWorkerUrl, { type: "module" }),
});
const content = await pdf.importPdf(pdfBytes, JSON.stringify({ dpi: 300, pages: [1] }));
```

`/pdf/web` and `/pdf/node` are the module itself, synchronous, with its
memory maximum but no worker and no time limit: a host that uses them runs
the module in a worker of its own within a time limit, and drops an instance once it has refused a PDF for
memory, thrown from a panic or trapped, since a later call on it can trap.
The web module is initialised on its own, as the Studio module is:

```js
import initPdf, { normalizePdf } from "@makersbrain/studio-sdk/pdf/web";
await initPdf();
const [page] = normalizePdf(pdfBytes, 203, true);
```

`normalizePdf(bytes, dpi, firstPageOnly)` returns the pages, each a `PdfPage`:
`page` and `sourcePage` (the PDF page, from 1), `widthUm`, `heightUm`,
`rasterWidth`, `rasterHeight` and the grey `pixels`, one byte a pixel, in a
`Uint8Array`. `extractLaPostePdf(code, bytes, dpi)` returns the occupied
stamps of a La Poste sheet, each a `LaPosteStamp`: a `PdfPage` of the stamp
with its `slot`. Until story E2-38 the Studio module exported both, returning
the same fields as JSON text with the pixels as an array of numbers.

`importPdf(bytes, optionsJson)` and `importLaPoste(bytes, optionsJson)`
(story E3-05) are `Engine.importPdf` and `Engine.importLaPoste`: the same
imports in v6 terms, each image a grey PNG with its `resource` (its
SHA-256, length and media type) and its `bytes` in a `Uint8Array`.
`importPdf` takes `{"dpi": 300, "pages": [1]}` and returns an
`ImportedContent`, each page with one image element that covers it;
`importLaPoste` takes `{"format": "L24A", "dpi": 203, "pages": [1]}` and
returns an `ImportedStamp` for each occupied slot.

`putResource(sha256, mediaType, bytes)` keeps a resource's bytes in the
module's store, once (story E2-35). A version 5 document then names the
resource with its `sha256` and an empty `dataBase64`, and every function of
the Studio module that reads a document reads it from the store, giving the result and error the document with its
data gives; one the store lacks rejects with the wire error
`{version: 1, code: "resource.missing", message, details: {field}}`, whose
`field` points at the empty data in the call's input, such as
`/1/resources/0/dataBase64` in a batch. `putResource` rejects bytes that do
not have the hash with `resource.hash_mismatch` and more than 50 MiB with
`resource.too_large`, and accepts a hash it holds again without hashing
anything. The store holds at most 256 MiB in all, and refuses a new resource
past that with `resource.store_full` (story E2-47).
`retainResources(keepJson)` keeps only the resources whose SHA-256 is in the
JSON array `keepJson` and drops the others, which a later `putResource`
stores again; text that is not a JSON array of 64-digit lower-case hex
strings rejects with `request.invalid_json` and drops nothing.
`fixtures/engine-errors.json` has a case for each.

```js
putResource(sha256, "image/png", bytes);
const stored = { ...document, resources: [{ ...resource, dataBase64: "" }] };
const png = renderPng(JSON.stringify(stored));
// The document is closed: keep only what the open ones use.
retainResources(JSON.stringify([]));
```

`evaluate(source, contextJson)` evaluates a template as
`evaluateTemplateContext` does, with the record, the locale and the date in
one JSON context, `{"record": {...}, "locale": "fr", "currentDate":
"2026-12-24"}`; `locale` defaults to `en` and `currentDate` to `1970-01-01`,
and any other key is refused with `request.invalid_json`. It is
`Engine.evaluate`, which the editor's inline host calls synchronously (story
E2-39).

`validate(json, optionsJson)` validates a v6 document's bytes (a
`Uint8Array`) with `mb_studio_render::model::validate`, as a flat
`.mbs.json` file or a package's `document.json`: `optionsJson` is
`{"container": "flat"}` or `{"container": "package"}`. It returns JSON,
`{"valid": true, "document": {...}}` with the document as the model types
write it, or `{"valid": false, "errors": [...]}` with at most 100 errors of
the form below, of the `document.*` codes of the v6 validation. It throws
only for its options (story E2-40); `docs/engine-api.md` describes it.

The functions of v6 documents (story E3-04) take the document as its JSON
bytes, a `Uint8Array`, and their other arguments as JSON text, hold the
document to the schema but not to the rules, and read resources without
data from the store. `renderPage(document, page,
optionsJson)` returns an `RgbaPage`, `{kind: "rgba", width, height, dpi,
pixels, media}`, the page drawn in opaque black and white through the output
profile of `optionsJson`, `{"dpi": 203, "profile": "thermal"}`, filled with
a `record` (an index or a row) when it names one. `measure` returns the
elements' bounds of each page and a `layoutVersion`; `materialize` returns
`[{"document", "copies"}]`, one filled document per record with its copies
from the document's `quantityField`; `planZoneBatchV6` and
`materializeZoneBatchV6` plan and fill zone batches of one page; `fields`
lists the fields a document's expressions read and `resolveRecord` computes
a record's derived columns, leniently with `"lenient": true`.
`docs/engine-api.md` describes them ("The v6 functions").

```js
const bytes = new TextEncoder().encode(JSON.stringify(document));
const page = renderPage(bytes, "page-1", JSON.stringify({ dpi: 203, profile: "thermal", record: 0 }));
const [{ document: filled, copies }] = JSON.parse(materialize(bytes, JSON.stringify({ records: { indices: [0] } })));
```

`projectForPrint(document, profile, requestJson)` returns the v5 documents
of a print job for the local agent and the cloud, which take whole
documents, until C2 moves them to v6 and deletes it (story E3-06):
`[{"document", "copies", "record", "page"}]`, for each record of
`requestJson` each page of the output profile `profile`, projected in the
form of the editor's `toSdkDocument`, with every resource's `dataBase64`
written from the store. `requestJson` gives the records, as `materialize`
takes them, and the limits, `{"limits": {"requestBytes": 6291456,
"documentBytes": 6291456}}` when left out, mb-printer-cli's default
`max_document_bytes`, which the agent applies to a whole `/v1/jobs` body on
both routes; a job over them throws `print.too_large` before any document is
written. `docs/engine-api.md` describes it ("The print form until C2").

```js
const job = JSON.parse(projectForPrint(bytes, "thermal", JSON.stringify({ records: { indices: [0, 1] } })));
```

The outputs of a v6 document (story E3-05): `exportDocument(document,
requestJson)` returns a PDF or a PNG of the pages of each record
(`ExportRequest`, `{"format": "pdf", "profile": "sheet", "records":
{"indices": [0, 1]}}`), drawn through the output profile at its `dpi` or
300, onto the sheets of a `label-sheet` profile's imposition, or the SVG of
one page of one record, written from the page's scene (story E4-29), as an
`ExportedFile` (story E4-24): `bytes`, a `Uint8Array`, and `notices`, what
the file could not keep as the document asks, each a `StudioNotice` in the
shape of the wire error, such as `export.font_outlined` for a font whose
licence forbids embedding it, or `export.font_unembeddable` for one the file
cannot embed, whose `details.font` names the family; `cut`
throws `export.unsupported`. `planSheetV6(requestJson)` returns the
sheet plan of an imposition (`SheetPlanRequest`), and
`renderMonoPageV6(document, page, optionsJson)` the `MonoPage` of a page,
as `renderMonoPage` returns it for a v5 document, for the printer module's
`plan`. `docs/engine-api.md` describes them ("The v6 outputs").

```js
const { bytes: pdf, notices } = exportDocument(bytes, JSON.stringify({ format: "pdf", profile: "thermal", records: { indices: [0, 1] } }));
const mono = renderMonoPageV6(bytes, "page-1", JSON.stringify({ dpi: 203, profile: "thermal", record: 1 }));
```

## Errors

Every export that can fail throws a plain object, the `StudioError` of the
package types: `{ version: 1, code, message, details? }`. `code` is a dotted
lower-case code such as `render.barcode`, `message` the code's fixed English
sentence, and `details` holds only indices (`item`, `page`), a JSON pointer
into the document (`field`, such as `/elements/3`) and, for
`render.qr_too_small`, the printer `dots` a fitted QR code needs, which its
message names as `{dots}` (story E3-02), and for `print.too_large` the
`limit` a print job is over (`"request"` or `"document"`), its size in
`bytes` and the limit in `limitBytes`; its message names the service as
`{service}`, for the host to fill in (story E3-06). No error holds a value
from the request, such as a document's name or an element's text (story
E2-36).
`fixtures/engine-errors.json` lists every code with its message and a request
that triggers it; `docs/engine-api.md` describes them.

```js
try {
  renderPacked(documentJson);
} catch (error) {
  console.log(error.code, error.message); // "render.barcode", "A barcode's data cannot be encoded in its barcode type."
}
```

`renderMonoPage(documentJson)` returns the page a thermal print plans from, a
`MonoPage`: `kind: "mono"`, `width`, `height`, `dpi`, the dots packed most
significant bit first in a `Uint8Array` `pixels`, and the document's `media`
in micrometres. The printer package's `plan(modelId, pages, optionsJson)`
plans such pages.

The authoritative Draft 2020-12 document schema is published at
`@makersbrain/studio-sdk/schema.json` (v5, with `schema-v4.json` and
`schema-v5.json`); generated structural declarations are available from
`@makersbrain/studio-sdk/schema`.

Within this repository, tests may use the stable generated entrypoints
`mb-studio-sdk/crates/mb-studio-wasm/pkg/web/mb_studio_wasm.js` and
`pkg/web/mb_studio_pdf.js` after running `npm run build` in this package.

## Build identity

`buildInfo()` returns JSON describing the embedded module: `name`
(`mb-studio-wasm`), `version`, the full git `commit` it was compiled from and
whether the tree was `dirty`. It has no `protocolSourceCommit`: this module
plans nothing. `build.rs` reads the commit from git; set
`MB_STUDIO_SDK_GIT_COMMIT` (and optionally `MB_STUDIO_SDK_GIT_DIRTY=1`) when
building from an archive or container without a repository. They are not the
printer package's `MB_SDK_GIT_COMMIT` and `MB_SDK_GIT_DIRTY`, so one build can
stamp each package with its own commit.

## PDF limitations

PDF decoding uses the pinned memory-safe pure-Rust Hayro backend. Embedded PDF
fonts and Hayro's permissively licensed substitutes for the 14 standard PDF
fonts are supported. CJK fonts must be embedded by the PDF producer; there is no
portable implicit system-font lookup. Encrypted or password-protected PDFs are
unsupported and return a distinct rejection. Malformed PDFs and pages over the
configured raster limit are also rejected.

## Build

Generated bindings use `wasm-bindgen-cli 0.2.127`. Each module is compiled
with the workspace's `wasm-release` profile (LTO, one codegen unit,
`opt-level = "s"`, and `opt-level = 3` for text layout's `parley`,
`parley_engine`, `harfrust`, `read-fonts` and `icu_segmenter`), the Studio
module from the crate's default feature `studio`, which builds
mb-studio-render's `text-layout` with parley and its `pdf` with krilla, each
from its MakersBrain fork, and the PDF module from its feature `import-pdf`
alone, and then optimised with `wasm-opt -Oz` from binaryen 129, which also
drops its name section. Package metadata records the generator, the optimiser
and the license, and the tarball includes the complete AGPL-3.0-or-later
license text. The package is not published to a registry: it is marked
`private`, and each release attaches its tarball to the GitHub release
(`VERSIONING.md`).
