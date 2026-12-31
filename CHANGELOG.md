<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# Changelog

All notable changes follow Keep a Changelog; versions follow Semantic
Versioning as `VERSIONING.md` applies it.

## Unreleased

These changes make the first release, 0.1.0.

- mb-studio-sdk was extracted from `MakersBrain/mb-printer-sdk` `main` at
  commit `fb3c2e75cca1dab7671970ac9bef6485986e2df0` with `git filter-repo`,
  history included (story E2-13): the crates `mb-studio-render` and
  `mb-studio-wasm`, the npm package `@makersbrain/studio-sdk`, the tools
  `convert-v5` and `generate-types`, the Studio v6 schema, the `.mbs`
  package contract and the output profile, the v4 and v5 label schemas, and
  their fixtures, the WebAssembly goldens and the E2-02 document records.
  The code, its results and its error texts are those of that commit; the
  changes before it are in mb-printer-sdk's `CHANGELOG.md`, and the pull
  request references of the kept commit messages name
  `MakersBrain/mb-printer-sdk`. `docs/extraction/` records the paths kept
  and the message rewrite.
- The repository is a Cargo workspace of its own (`mb-studio-render`,
  `mb-studio-wasm` and `tools/convert-v5`; `tools/generate-types` stays a
  workspace apart). Its `Cargo.lock` is derived from mb-printer-sdk's, so
  every kept package has the version it had there. No crate depends on a
  crate of mb-printer-sdk: `mb-printer-core` is a dev-dependency only, at a
  git revision of mb-printer-sdk `main`, for the tests that check documents
  against the printer catalogue, the head fitting and the planned bytes.
- The package scripts build and test `@makersbrain/studio-sdk` alone, and
  its `PROVENANCE.json`, `repository`, `homepage` and `bugs` name
  mb-studio-sdk.
- The history check (`scripts/check_research_boundary.py`) allows `.pdf`
  files under `fixtures/` and `crates/*/fixtures/` only and has no protocol
  metadata check; every other banned suffix and the 1,000,000-byte limit
  stay.
- The Studio SDK has its own version line, starting at 0.1.0, one lockstep
  version for `mb-studio-render`, `mb-studio-wasm` and
  `@makersbrain/studio-sdk` (story E2-15). `VERSION` records it, and
  `scripts/check_release_version.sh` checks it against the workspace
  manifest, the package manifest and its lock file, and the tag. A `v*` tag
  runs `.github/workflows/release.yml`, which makes a GitHub release with
  the `mb-studio-render` crate archive, the npm tarball, `SHA256SUMS`, an
  SPDX SBOM and provenance, and publishes to no registry.
- Every export of `@makersbrain/studio-sdk` that can fail throws the wire
  error of section 8.2 of mb-studio's architecture review plan (story
  E2-36): a plain object `{ version: 1, code, message, details? }`, typed
  `StudioError` in the package types. The message is the code's fixed
  English sentence and `details` holds only indices and a JSON pointer, so no
  error holds a value from the request. Before, ten exports threw the Rust
  error's text as a string, which could quote the document, and the five
  structured ones (`materializeRecord`, `planZoneBatch`,
  `materializeZoneBatch`, `planSheet`, `buildSheetPdf`) threw `Error`s with
  the text and details of other keys (`count`, `element`, `index`, sizes);
  they keep their codes, except that three sheet codes and two serialisation
  codes no request could reach now read as `sheet.raster_too_large`,
  `materialize.limit_exceeded` and `sheet.limit_exceeded`. `renderBatchPdf`
  of no label rejects with the new `request.empty_batch`, and of more labels
  than one call takes with `request.too_many_documents`. In Rust, the
  functions of `mb-studio-wasm` return `StudioError` (with `ErrorCode` and
  `ErrorDetails`) instead of `String`, `SheetApiError` and
  `MaterializeApiError`; `StudioError::text` keeps the old text.
  `mb_studio_render::v5::sheet::SheetError::code` is removed: the codes of
  the sheet errors are those of `mb-studio-wasm`'s `ErrorCode`.
  `fixtures/engine-errors.json` lists the 44 codes with their messages and a
  request for each, which `tests/engine_errors.rs` runs natively and the
  package's tests in Node and Chromium, and the codes mb-studio's hosts add
  (`hostCodes`). The package types add the `StudioErrorCode` union.
  `validateDocument` still returns the validation's texts as its result,
  until E3 moves the editor to the v6 `Engine.validate` (E2-40).
- The Studio module keeps resources in a store by hash (story E2-35).
  `putResource(sha256, mediaType, bytes)` (`put_resource` in
  `mb-studio-wasm`, over the new `mb_studio_render::store::ResourceStore`)
  hashes the bytes once and rejects a mismatch with `resource.hash_mismatch`
  and more than 50 MiB with `resource.too_large`; putting a hash again
  succeeds without hashing. A resource with an empty `dataBase64` in a
  version 5 document (not a version 4 one) is read from the store
  (`v5::Document::resolve_resources`, `Resource::stored`), and validation
  no longer hashes it; the hash of zero bytes keeps meaning a real empty
  resource. Every document function gives a store-backed document the
  results and errors of the document with its data, input and output limits
  included (only the column of a JSON syntax error after an emptied
  resource, in the error's text, differs), and rejects a resource the store
  lacks with `resource.missing` and the field of its data, such as
  `/1/resources/0/dataBase64` in a batch. The three codes join `ErrorCode`
  and `fixtures/engine-errors.json`, which now lists 47 codes;
  `resource.missing` leaves its `hostCodes`, and its message is now "A
  resource the call refers to is not in the label engine." for the module
  and the hosts alike. `validateDocument` can now reject, with
  `resource.missing` only. The `hash-count` feature, for test builds,
  counts the resources hashed.
- A put into the resource store takes the memory of its bytes once (story
  E2-46). `put_resource` and `ResourceStore::put` take `bytes: Vec<u8>`
  instead of `&[u8]`, and the store keeps that vector:
  `store::StoredBytes` holds an `Arc<Vec<u8>>` instead of an `Arc<[u8]>`, so
  in the Studio module the block wasm-bindgen copies the `Uint8Array` into
  is the block the store holds, instead of a second copy beside a freed
  argument. A put of a hash the store holds still compares the bytes, and
  frees the argument. With the E2-42 harness, 50,000,000 bytes put in five
  orders grow the module's memory by 1.000 to 1.022 times the bytes held
  when put directly and 1.004 to 1.026 times through mb-studio's worker,
  where they grew it by 1.033 to 2.024 and 1.041 to 2.032 times. The
  JavaScript `putResource(sha256, mediaType, bytes)` does not change.
  `tests/put_allocation.rs` checks natively that a put allocates no copy
  of its bytes and frees what it does not keep, and the Node and Chromium
  tests that the module's memory grows by at most 1.05 times the bytes put
  into a fresh instance.
- The resource store keeps only what the open documents use, under a
  ceiling (story E2-47). `@makersbrain/studio-sdk` exports
  `retainResources(keepJson)` (`retain_resources` in `mb-studio-wasm`, over
  the new `ResourceStore::retain`), `Engine.retainResources`: it keeps the
  resources whose SHA-256 is in the JSON array and drops the others, which a
  later put stores again; text that is not a JSON array of strings, or a
  string that is not 64 lower-case hex digits, rejects with
  `request.invalid_json` and leaves the store as it was. A store holds at
  most 256 MiB in all (`store::MAX_STORE_BYTES`): a put of a new resource
  past that rejects with the new code `resource.store_full`, "The label
  engine has no room for more images or fonts.", before it is hashed
  (`StoreError::Full`; `ResourceStore::with_ceiling`, `held_bytes` and
  `ceiling` are new). `fixtures/engine-errors.json` now lists 48 codes, with
  a case for the new code and for each refusal of `retainResources`; a case
  may name the feature it needs. The `small-store` feature, for test builds,
  lowers the module store's ceiling to 1 KiB, in which the
  `resource.store_full` case runs natively; the Node and Chromium tests of
  the shipped build skip that case, and check that a retain keeps what it
  lists, drops the rest, refuses bad text unchanged, and frees memory for
  the next puts. `docs/engine-api.md` gives the rule in place of "The stores
  live as long as the engine and evict nothing".
- `@makersbrain/studio-sdk` exports `evaluate(source, contextJson)`,
  `Engine.evaluate`, which mb-studio's inline host calls synchronously
  (story E2-39). It evaluates a template as `evaluateTemplateContext` does,
  with the same results and the same template error codes, from one JSON
  context: `record`, and `locale` and `currentDate`, which default to `en`
  and `1970-01-01`; any other key is refused with `request.invalid_json`.
  `docs/engine-api.md` describes the context.
- `@makersbrain/studio-sdk` exports `validate(json, optionsJson)`, the v6
  `Engine.validate` (story E2-40): `mb_studio_render::model::validate` of a
  document's bytes as a flat file or a package's `document.json`, returning
  `{ valid: true, document }` or `{ valid: false, errors }`, the errors wire
  errors of the v6 validation's `document.*` codes. It throws only for its
  options, with `request.too_large` or `request.invalid_json`.
  `mb-studio-wasm` now builds `mb-studio-render` with its `model` feature
  (`validate_json` in Rust); `validate` is in the Studio module, not the PDF
  module. After `wasm-opt -Oz` and brotli at quality 11, as the build script
  prints them, that takes the Studio module from 2,634,228 to 3,230,525
  bytes raw and from 775,094 to 899,083 bytes brotli, within the 6.1 MB raw
  and 2.0 MB brotli that story E2-05 allows. Writing the returned document
  costs about 8.7 KB brotli of the growth. To keep the rest down,
  `mb-studio-render` matches the schema's seven string patterns by hand
  (`src/model/pattern.rs`) instead of with the regress crate and its Unicode
  tables, about 67 KB brotli; the generated types call it unchanged, and a
  test holds it to regress.
  `fixtures/engine-errors.json` gains the options cases and
  `validationCases`, the result of every v6 fixture.
- PDF import is a WebAssembly module of its own, the package export
  `@makersbrain/studio-sdk/pdf` (with `/pdf/web` and `/pdf/node`), built from
  `mb-studio-wasm`'s new `import-pdf` feature without its new default feature
  `studio` (story E2-38). `normalizePdf` and `extractLaPostePdf` moved there
  from the Studio module, which keeps its other functions, holds no PDF
  reader (hayro) and is 1,129,930 bytes smaller after brotli (774,965
  against 1,904,895). Both functions keep their parameters and throw the
  wire errors of `fixtures/engine-errors.json`, as the Studio module's
  exports do: the PDF module's types declare `StudioError` too, and the
  tests run those cases in the PDF module. They return an array of objects
  with the same fields instead of JSON text, the grey pixels as a
  `Uint8Array` instead of an array of numbers
  (`PdfPage` and `LaPosteStamp`); the pixels are byte for byte the same,
  which `fixtures/pdf-import/records.json` records and the Node and browser
  tests check. A PDF whose results came close to the JSON output limit,
  128 MiB of text, now imports; the pixel limits are unchanged.
- `scripts/test_wasm_browser.sh` passes only when the page reports a pass:
  it matched the pass marker in the page's own script text before, so it
  could not fail.
- `mb-studio-render` projects one page of a v6 document onto the v5
  document today's renderer draws (story E3-01):
  `project::project_page(document, page, profile, options)`, with both the
  `model` and `v5` features, writes what mb-studio's `toThermalDocument`
  (`options.thermal`) or `toSdkDocument` writes, read from v6, with
  resources by hash; an element v5 cannot draw yet is refused with
  `project.unsupported` and its index until story E3-02. Two thermal
  records of `tools/convert-v5` gain a `v6` raster, because v6 reads an
  image's crop in permille of the image (E1 question 4): `image-crop-small`,
  which v5 refused, prints the quarter of its image, and `images` prints its
  two crops of a 1,200-pixel image as the converter reports them
  (`image.crop_output_changes`). Every other record, golden and fixture is
  unchanged. The WebAssembly engine does not use the projection yet (story
  E3-04).
- The projection draws as SVG resources what the editor draws as SVG
  (story E3-02), the ports of mb-studio's `printsAsSvg`,
  `thermalSvgResource` and `thermalQrResource`: polygons, stars and paths,
  and rectangles, ellipses, triangles and lines with a pattern, a gradient
  of two stops or more, a dash, rounded corners or a round or square cap
  become a v5 `svg` element whose drawing carries the opacity, and in the
  print form a QR code fitted to its box is drawn with its modules snapped
  to printer dots. The drawings follow the document's resources, by hash;
  a page without one writes no SVG resource. Every golden of
  `tools/convert-v5` now prints its record's `editor` raster. The QR
  matrix is the `qrcode` npm package's (segments, version and mask), held
  to it by `fixtures/qr/npm-qrcode.json`, which
  `scripts/generate_qr_fixture.ts` writes. A fitted QR code with fewer
  dots than it needs is refused with the new `render.qr_too_small`,
  "This QR code needs at least {dots} printer dots. Enlarge it or shorten
  its data.", whose `details.dots` gives them, and data no QR code holds
  with `render.qr`; `StudioError::from_projection` gives their wire
  errors, `fixtures/engine-errors.json` lists 49 codes, and its new case
  runs natively only. `libm`, already in the tree, becomes a direct
  dependency of the `v5` feature, so that a drawing's corners are the same
  on every target. When mb-studio re-pins past this change, it adds
  `render.qr_too_small` to `STUDIO_ERROR_CODES`, at index 10 after
  `render.qr`; accepts `details.dots`, a non-negative integer, in
  `isEngineError` and `EngineErrorDetails`; and shows the message with
  `{dots}` replaced by `details.dots`.
- `mb_studio_render::template` holds the template expressions every
  document version shares (story E3-03). The evaluator moved there from
  `v5::template`, which re-exports it, unchanged but for a hand-written
  `Display` with the same texts, so that it builds with the `model` feature
  alone, and `TemplateError::code`, the code of the engine's `template.*`
  error. With `model`, `materialize` fills a copy of a v6 document with one
  record, after `resolve_record` has computed the record's derived columns,
  and returns the record's copies from `quantityField` (`quantity`), and
  `fields` lists the fields the document's expressions read: the ports of
  mb-studio's `materializeRecord`, `resolveRecord`, `reviewQuantities`,
  `documentFields`, `documentInputs` and `placeholderFields`, which E3
  deletes. Paragraph settings, which the v4 model does not have, follow
  their paragraphs in the copy: the lines a value's line feeds add take the
  settings of the paragraph that holds the expression, and those of a
  paragraph that an expression's own line feeds join to the one before are
  dropped.
  `fixtures/template/v6-documents.json` records what those
  TypeScript functions give for the corpus `template` golden, the converted
  known labels (the Sheets templates among them) and the template cases of
  mb-studio's `derived.test.ts` and `placeholders.test.ts`, and
  `tests/template_v6.rs` holds the Rust functions to it.
  `scripts/generate_template_v6_fixture.ts` writes the file again from an
  mb-studio checkout with Bun, or checks it with `--check`. The package, the
  v5 functions and their results do not change.
- `tests/package_folder.rs` runs the `.mbs` package's reference reader over
  every `.mbs` file of the folder `MB_PACKAGE_FOLDER` names and writes one
  JSON line for each, its code and `details.item` or its notices, to the
  file `MB_PACKAGE_RESULTS` names (story E3-18, proposed with E3-17): so
  mb-studio records the reference's results for its reader's differential
  test and for the packages its writer makes, without a crate of its own.
  Without the variable the test reads the committed fixtures.
- `convert-v5 --allow-over-flat-limit` (`Options::allow_over_flat_limit`)
  writes a document larger than the 16 MiB a flat `.mbs.json` may be,
  instead of refusing it with `document.too_large`, when it is valid as a
  `.mbs` package would hold it, for mb-studio's
  `tools/convert-drive --package` to write as a package (story E3-18). The
  converter still refuses such a document by default, and the option
  changes nothing for a document within the limit.
- `@makersbrain/studio-sdk` reads v6 documents (story E3-04). It exports
  the `Engine` methods `renderPage`, `measure`, `materialize`,
  `planZoneBatchV6` and `materializeZoneBatchV6`, over the projection and
  `mb_studio_render::template`, and `fields` and `resolveRecord`, which the
  editor's inline host needs for the canvas; each takes the document's
  JSON bytes, `docs/engine-api.md` describes them ("The v6 functions") and
  the package types declare `RgbaPage`. `renderPage` draws each converted
  golden as its thermal record, as opaque black and white RGBA pixels with
  the page's media; `materialize` returns each record's copies from the
  document's `quantityField` beside its document; the zone batch plans
  equal the v5 `planZoneBatch`'s; `resolveRecord` has a lenient mode, in
  which a failing derived column holds its error's text
  (`template::resolve_record_lenient`). The v6 functions call the v5 code
  with resource byte limits of 50 MiB, the store's, instead of 8 MiB, so a
  20 MB JPEG renders; an image over 25 megapixels is still refused with
  `render.resource`. The zone batch functions keep the suffix `V6` while
  the v5 `planZoneBatch` and `materializeZoneBatch`, which the editor's v5
  adapter calls, stay. `mb_studio_render::template` gains
  `plan_zone_batch` and `materialize_zone_batch` for v6 pages; a batch
  page keeps the output profiles that output its page, or else the default
  profile, listing it. Each v6
  function reads the document as I-JSON and holds it to the document
  limits and the schema before the model types, as `validate` does, but
  not to the rules: a document the schema refuses is `document.invalid`
  with the field of the first fault, so that numbers outside the schema's
  ranges never reach the v5 code, which they overflowed or kept busy for
  seconds (found in the review). The case of
  `render.qr_too_small` in `fixtures/engine-errors.json` is now
  `renderPage`'s, so the feature `projection` of the harness goes, and each
  new export has a case; `fixtures/engine-v6.json` records the rasters and
  results that `tests/engine_v6.rs`, the Node run and the Chromium run hold
  the module to. A wire error carries `details.dots` when it has them.
  `image`, already in the tree, becomes a dev-dependency of
  `mb-studio-wasm`, for the test's JPEG. The v5 functions and their results
  do not change. When mb-studio re-pins past this change, the `Engine`
  gains `fields` and `resolveRecord`, and its `materialize` returns each
  record's `copies` with its document.
- The v5 renderer refuses with `render.too_large` (`RenderError::TooLarge`)
  a glyph of more pixels than the page, of an embedded face or of the
  built-in one, which it rasterised or drew whole before clipping it, so
  that a glyph many times the page's size exhausted the memory or the time
  and stopped the module (found in the review of story E3-04). Text sizes
  the v6 schema allows reach it through `renderPage` and `measure`, and the
  v5 exports that render or measure had the same fault. An underline visits
  only the rows and columns inside its box. Every record, golden and
  fixture is unchanged.
- The v6 projection reads an empty `dataBase64` as bytes left out, as it
  reads an absent one, so a cropped image whose bytes are only in the store
  gives `project.resource_missing` and Studio's worker sends the page's
  resources and asks again; it gave `project.image_size` before (found in
  story E3-04's Studio half). An uncropped image was not affected.
- `@makersbrain/studio-sdk` exports `projectForPrint(document, profile,
  requestJson)`, the `Engine` method that gives the local agent and the
  cloud the v5 documents of a print job until C2, which deletes it (story
  E3-06): for each record of the request, as `materialize` takes them, one
  document for each page of the output profile, projected with `thermal`
  off, the form of the editor's `toSdkDocument`, with every resource's
  `dataBase64` written from the store, and the record's index and copies
  beside it. The caller gives the limits in bytes of JSON, of the documents
  of a request and of each document, both 6 MiB by default: mb-printer-cli's
  default `max_document_bytes`, which the agent applies to a whole
  `/v1/jobs` body, from the browser or from the cloud, so that the caller
  passes a `requestBytes` of at most that value less its envelope on both
  routes; a job over them is refused before any document is written with the
  new `print.too_large`, "This design is too large to print through
  {service}. Use smaller images, or print from this device.", whose
  `details.limit` (`"request"` or `"document"`), `details.bytes` and
  `details.limitBytes` give the limit, the size and the limit, and
  `details.item` the document. Each converted golden's document is what
  today's editor sends the agent for the file in every field the renderer
  reads, and prints its record's `saved` raster but where E1 question 4 or
  the editor's `auto` dither changes it
  (`tools/convert-v5/tests/projection.rs`, which takes `mb-studio-wasm` as a
  dev-dependency); `docs/engine-api.md` describes it ("The print form until
  C2"), `fixtures/engine-errors.json` lists 50 codes and two cases of the
  new one, and `fixtures/engine-v6.json` three calls of it. The result is
  written once, into a buffer of its length, each stored resource's base64
  straight from the store's bytes.
  `mb_studio_render::v5::Document::embed_stored_resources` writes a
  document's stored resources into it as canonical base64. Nothing else
  changes, and thermal output does not. When mb-studio re-pins past this
  change, it adds `print.too_large` to `STUDIO_ERROR_CODES`, at index 49
  after `resource.store_full`; accepts `details.limit`, `"request"` or
  `"document"`, and `details.bytes` and `details.limitBytes`, non-negative
  integers, in `isEngineError` and `EngineErrorDetails`; and shows the
  message with `{service}` replaced by the name of the route the job goes
  through.
- `@makersbrain/studio-sdk` writes the outputs of a v6 document (story
  E3-05). `exportDocument(document, requestJson)` is `Engine.export`: a
  batch PDF with `renderBatchPdf`'s code, the PDF of a `label-sheet`
  profile's imposition with `buildSheetPdf`'s, or a PNG with `renderPng`'s,
  of each page of each record projected through the profile, at the
  profile's `dpi` or 300 (a PNG may name its own); `svg` and `cut` are
  refused with the new code `export.unsupported`, "This export format is
  not available yet.", until E4 and E6b. `planSheetV6(requestJson)` is
  `Engine.planSheet` on a profile's imposition in micrometres, with the
  plan of the v5 `planSheet`. `renderMonoPageV6(document, page,
  optionsJson)` draws a page as `renderPage` does, as the `MonoPage` that
  the printer module's `plan` takes, for the worker's `Engine.planPrint`,
  whose planning stays in the worker. The batch PDF and the sheet PDF of
  the `template` golden with three records equal, byte for byte, those
  today's editor gets for the v5 `template` file
  (`fixtures/engine-outputs-today.json`, written from an mb-studio checkout
  by `scripts/generate_outputs_today_fixture.ts`), and the E2-02 plan
  records of the v5 corpus, replayed from the converted goldens, give the
  recorded plans (`tests/engine_print.rs`, with `mb-printer-core` as a
  dev-dependency of `mb-studio-wasm`). The labels of a sheet are projected
  at the `dpi` of the document's `thermal` profile, so a fitted QR code
  prints as today's sheet prints it, or at the sheet's without one. The sheet layouts and the plan move
  from `mb_studio_render::v5::sheet` to the version-neutral
  `mb_studio_render::impose`, which also reads a v6 imposition
  (`sheet_definition`); `v5::sheet` re-exports them, and
  `mb_studio_render::model` re-exports `OutputProfileImposition`,
  `OutputProfileKind`, `Sheet` and `Size`. An export fills and projects
  record by record, borrows each label once for all its copies, and
  shares the bytes of every resource among its pages: an inline resource's
  data is decoded once into a copy of the module's store
  (`ResourceStore::clone_with_ceiling`), so that 1,000 labels of a 3 MB
  document with an inline image take about 110 MiB natively, where they
  took 3 GB and stopped the module (found in review); data it cannot share
  is refused with `request.too_large` over 64 MiB in all, and an error of a
  record's page carries the record's `item`. `docs/engine-api.md` describes
  them ("The v6 outputs"); `fixtures/engine-outputs.json` records what the
  Node and Chromium runs hold the module to, `fixtures/engine-print.json`
  the plans of the 18 records of `images` and `image-crop-small`, whose v6
  rasters differ on purpose, and `fixtures/engine-errors.json` lists 51
  codes, `export.unsupported` at index 50 after `print.too_large`, and
  four cases of the three exports. The v5 functions and their results do
  not change but in one way: `planSheet` and `buildSheetPdf` refuse with
  `sheet.geometry_overflow` a length whose dots overflow 64 bits, which no
  sheet has, where the v5 conversion wrapped it to another number of dots.
  When mb-studio re-pins past this change, it adds `export.unsupported` to
  `STUDIO_ERROR_CODES`, at index 50 after `print.too_large`.
- `@makersbrain/studio-sdk/pdf` imports a PDF in v6 terms (story E3-05).
  `importPdf(bytes, optionsJson)` is `Engine.importPdf`: the pages
  `PdfImportOptions` names, or every page, each of its size in micrometres
  with one image element that covers it, stretched to it, whose id is
  `pdf-page-<page>` (the editor re-ids it on insert, as for a paste), and
  the images as resources, each once by SHA-256, with their bytes.
  `importLaPoste(bytes, optionsJson)` is `Engine.importLaPoste`: the
  occupied stamps of the `LaPosteImportOptions` format on the pages it
  names, each with its page, slot, size and image. Each image is the grey
  pixels of `normalizePdf` or `extractLaPostePdf` as an eight-bit grey PNG
  of the import's dpi, encoded in Rust with the png crate of the PNG
  export, where the editor encodes them on an `OffscreenCanvas` today. The
  stamps of the L24A and L16A records of `fixtures/pdf-import/records.json`
  decode to the pixels `extractLaPostePdf` cuts on the same platform, and in
  Node and Chromium to the SHA-256s of `records.json`, which are the pixels
  the editor's `inspectLaPoste` gives today; natively hayro draws 12 of the
  55 stamps with other pixels than the module. Both
  keep the old pair's limits, render only the pages asked for and drop
  each page once encoded; `importPdf` also holds a page to the 25
  megapixels of an image, and refuses a page over 100 m with
  `pdf.too_large` and `details.page`; a listed page that is 0, listed
  twice or past the last page is `request.invalid_json` with
  `details.item`. No code is added. The La Poste crop, the PDF
  normalisation and the grey raster move from `mb_studio_render::v5` to the
  version-neutral `mb_studio_render::import`; `v5::laposte`,
  `v5::pdf_import` and `v5::raster` re-export or wrap them, so the v5
  functions, their results and their error texts do not change.
  `docs/engine-api.md` describes them ("The v6 imports"), the package's
  types add `ImportedContent`, `ImportedPage`, `ImportedImage`,
  `ImportedResource`, `ImportedStamp` and `ImportedSize`, and
  `fixtures/engine-errors.json` adds ten cases of the two exports. hayro
  still bounds neither a stream's inflated size nor an embedded image's
  dimensions, so a PDF that inflates to gigabytes can exhaust the module's
  memory, as it could before ("Open for E2 and E4"); that needs a story of
  its own.
- CI's `rust-tests` job installs Ghostscript, poppler's tools and qpdf
  (the Ubuntu packages `ghostscript`, `poppler-utils` and `qpdf`) before
  `cargo test`, for the PDF tests of E4 (story E4-47).
  `mb-studio-render`'s `tests/pdf_support` finds them on `PATH`, runs them,
  and reads Ghostscript's `tiffsep` plates, under their spot names decoded,
  and poppler's grey render; both fail on a file the tool repairs or reads
  only in part. `tests/pdf_tools.rs` runs each tool on a page written by
  hand, whose spot colour overprints a black band in one place and knocks
  it out in another, and on damaged variants of it. A test that cannot find a tool skips and names the command that
  provides it, `nix shell nixpkgs#ghostscript nixpkgs#poppler-utils
  nixpkgs#qpdf -c cargo test --workspace --all-features --locked`; the job
  sets `MB_STUDIO_REQUIRE_PDF_TOOLS` (any value except empty or `0` counts),
  under which it fails instead. The
  crates and the package do not change.
- The PDF module bounds what one PDF can cost (story E3-51), where hayro
  bounds neither the bytes a stream inflates to nor the size of an image a
  page embeds. The module is linked with a memory maximum of 512 MiB, which
  every instance enforces, in Node and in browsers; legitimate PDFs
  measured peak at 240 MiB. `@makersbrain/studio-sdk/pdf` becomes the
  package's wrapper of the module: `normalizePdf`, `extractLaPostePdf`,
  `importPdf` and `importLaPoste` return promises and take an optional
  `{signal}` after the module's arguments, and each call runs in a worker
  and an instance of its own, a module worker in a browser and a worker
  thread in Node, which the wrapper terminates once the call is answered,
  one call at a time for each importer. The export's conditions are now
  `node` and `default`: it has lost its `require` condition, so CommonJS
  code loads it with `import()`, or with `require` from Node 20.19 and
  22.12. A call copies its PDF bytes when it is made and transfers the copy
  to its worker, and refuses bytes over the module's 16 MiB input limit
  (`PDF_INPUT_BYTES`) at once with the module's `request.too_large`. A PDF
  that runs out of the module's memory rejects with `pdf.too_large` and
  `details.limit` `"memory"`, and one that has not answered after 32 s with
  `"time"` (three times the slowest legitimate import measured when it was
  set, 2.64 s on a desktop, at the four times slower CPU of a mid-range
  phone; a 600 dpi CMYK scan measured later leaves two to two and a half
  times); any other trap, a stack overflow included, is `pdf.invalid`, and
  a cancelled call rejects with its signal's reason. No code is added.
  `details.limit` (`Limit`, renamed from `PrintLimit`) takes `"memory"` and
  `"time"` beside `"request"` and `"document"`. The module itself answers
  `pdf.too_large`, `"memory"`, for a call during which an allocation
  failed, which its allocator notes (the crate's only unsafe code, in the
  PDF module's build alone), and its other panics throw `pdf.invalid`
  instead of trapping. `createPdfImporter({module, startWorker, timeMs})`
  takes a compiled module and a way to start the worker, the new export
  `@makersbrain/studio-sdk/pdf/worker`. `/pdf/web` and `/pdf/node` stay the
  module itself, synchronous, with its memory maximum but no worker and no
  time limit; an instance of them is dropped once it has refused a PDF for
  memory, panicked or trapped. The 30 PDFs of `fixtures/pdf-bombs`, the
  review's and ours, are each answered within 5 s in Node and Chromium,
  17 of them refused with `"memory"`, a Node process growing by 508 MiB at
  most; the 396 PDFs of the review's corpus import as before. A 600 dpi A4
  scan with a soft mask of the page's size is refused at 300 dpi (531 MiB
  in grey, 601 MiB in colour, which is refused at 203 dpi too), since
  hayro expands such an image to RGBA at its own resolution before it
  scales it, and so is a 600 dpi A4 scan as a 16-bit RGB PNG. A worker
  adds 29 to 48 ms to a call in Node and 6 ms in Chromium.
  `docs/engine-api.md` describes the bounds ("The PDF module's bounds").
  Natively `mb_studio_render::import::pdf` stays unbounded: a native caller
  that takes untrusted PDFs runs the import in a child process with a
  memory limit and a timeout.
- The test that large and hostile PDFs are refused with typed errors gives
  each refusal 30 s in an unoptimised build and 5 s in a release build. On
  GitHub's runners the debug build had taken 5.5 s for five A4 pages at
  300 dpi, failing pull requests that did not touch the import.
- The v5 renderer draws an ellipse's outline as the band `strokeWidth` wide
  about the ellipse that runs half the outline's width inside its box: the
  dots whose centre is within half the outline's width of that ellipse, as
  an SVG stroke of it covers them. The outline is as wide as `strokeWidth`
  all round and its outer edge meets the box at the ends of both axes. An
  outline at least half as wide as the box's shorter side leaves no hole,
  and like the stroke it covers the whole ellipse and a little past it at
  the shoulders, so a thicker outline never prints fewer dots: a 6 by 4 mm
  ellipse with a 2 mm outline prints 1,224 dots at 203 dpi, the filled
  ellipse 1,208. One as wide as the shorter side or wider fills the
  ellipse. Before, the ring test kept the dots within about 4t / (w h) of
  the edge, in parts of the radius, where a ring t dots wide needs about
  4t / w, so an ellipse printed almost none of its outline: at 203 dpi a 15
  by 9 mm ellipse printed 4 dots of a 0.6 mm outline, where it now prints
  1,464 (a rectangle of the same box 1,820), none of a 0.2 mm one (now
  592), and a 40 by 25 mm ellipse 28 dots of a 1 mm outline (now 6,428).
  The outline a filled v5 ellipse adds when it names a `strokeColor`, and so
  the stroke of a v6 ellipse with a fill, is drawn the same way; a filled
  ellipse's fill does not change. The native outline now prints where the
  projection's drawing of the same ellipse (`printsAsSvg`) prints and where
  mb-studio's canvas shows it (`insetOutline`), within the few dots resvg's
  96 pixels per inch allow (`tests/project.rs`), and a one- or two-dot
  outline is a closed ring on flat ellipses too (`tests/v5_ellipse.rs`
  checks up to 8 to 1). As a stroke's, the band's outer edge reaches under
  a dot past the ellipse the box inscribes at the shoulders, inside the
  box, so the outline of a filled ellipse can show a few dots past its
  fill; and where the centre line turns tighter than half the outline, at
  the ends of a flat ellipse with a thick outline, the band fills in the
  inside of the turn, as a stroke does.
- This deliberately breaks thermal byte identity for outlined ellipses:
  every label with an unfilled ellipse, or a filled one whose outline
  prints over its fill, prints other dots than any earlier build. The
  records of such labels are written again, each with its own switch: the
  `editor` and `saved` rasters of `common`, `elements`, `groups` and
  `media-round` in `tools/convert-v5/fixtures/expected/*.thermal.json`
  (`UPDATE_THERMAL_RECORDS`), the 27 plan records of those four and of
  `golden/shapes` in `fixtures/thermal-plan/records.json`
  (`UPDATE_THERMAL_PLANS`), their four pages in `fixtures/engine-v6.json`
  (`UPDATE_ENGINE_V6`), and the SHA-256 of the `shapes` case of
  `fixtures/wasm/render-goldens.json` and of its copy in
  `crates/mb-studio-render/fixtures/wasm/`. The PDF import's input,
  `fixtures/pdf-import/render-goldens.pdf`, keeps its bytes. No API, error
  text or document changes, and a filled ellipse without an outline colour
  prints the same bytes as before.
- CI checks the sizes of the WebAssembly modules (story E4-03).
  `scripts/build_wasm_packages.sh` measures every module of `pkg/web` and
  writes the raw and brotli sizes it prints to `target/wasm-sizes.json`
  (removing an earlier build's first), and `scripts/check_wasm_size.py`, which
  `npm-wasm-runtime` runs after `npm run build`, holds them to
  `scripts/wasm-size-ceilings.json`: it fails when a module is over its raw
  or brotli ceiling, when the build wrote a module that has no ceiling, or
  when a module that has one was not built, and writes a GitHub `::warning::`
  when the Studio module passes 2,000,000 bytes brotli, spike S3's trigger
  for a small inline module. The Studio module's ceiling is story E2-05's
  6,100,000 bytes raw and 2,000,000 brotli, so today the trigger fires only
  with the failure, until a later change raises that ceiling. The PDF
  module's is its size on `main` at `e81de47`, from a local `npm run build`
  with Rust 1.98.0, plus 10 %, rounded up: 3,831,030 bytes raw and 1,459,086
  brotli, from 3,482,754 and 1,326,441. The Studio module was 3,451,438
  bytes raw and 975,047 brotli in the same local build. CI's build of that
  commit gave 3,451,920 and 975,056 for the Studio module and 3,483,245 and
  1,325,639 for the PDF module: about 490 bytes more raw, which the paths
  of the build machine in panic messages likely explain. The Studio module
  records the commit it is built from (`buildInfo`), so its brotli size
  moves by up to about 1.5 KB from one commit to the next. A unit test
  holds CI to running the check after the build. The modules, the crates
  and the package do not change.
- `mb-studio-render` has a `text-layout` feature, which adds parley 0.14
  without its `system` and `complex-scripts` features (story E4-01), and the
  Studio module's `studio` feature turns it on. The workspace's
  `[patch.crates-io]` takes `parley` from the MakersBrain fork
  (`https://github.com/MakersBrain/parley`, branch
  `makersbrain/soft-hyphen-first-opportunity`, commit `29fd529`), which is
  linebender/parley#999 plus a fix that keeps a line whose first break
  opportunity is a soft hyphen in its box; the fork's `fontique`,
  `parlance`, `parley_engine`, `parley_data` and `parley_emoji` come with
  it. `tests/soft_hyphen.rs` holds the two fixes on spike S2's narrow-box
  corpus and fails with crates.io's parley. The `wasm-release` profile
  builds `parley`, `parley_engine`, `harfrust`, `read-fonts` and
  `icu_segmenter` at `opt-level = 3`. No code calls parley yet, so the
  Studio module carries none of it: 3,450,962 bytes raw and 974,588 brotli,
  from 3,451,406 and 974,800 (`npm run build` from git archives, so with the
  build stamp `unknown`). The `read-fonts` table also reaches hayro's
  read-fonts 0.39, which adds about 11 KB raw and 2 KB brotli to the PDF
  module; with the lock's moves below, the PDF module grows to 3,489,576
  bytes raw and 1,327,342 brotli, from 3,482,754 and 1,326,441. The fork
  needs smallvec 1.16 and the icu4x 2.4 crates, so `Cargo.lock` moves
  smallvec from 1.15.2 to 1.16.7 and the icu4x crates from 2.3 to 2.4. While
  the fork is patched in, the `.crate` archive, which `cargo package` writes
  without `[patch]`, has no text layout: CI and the release test it with
  every feature but `text-layout`, turning the feature on there stops the
  build with a message that names the fork
  (`crates/mb-studio-render/build.rs`, `.cargo/config.toml`), and the
  release notes say so. Cargo reads `.cargo/config.toml` only when it runs
  inside the checkout, so `scripts/build_wasm_packages.sh` now runs cargo
  from the SDK's root. The dependency inventory names the repository and
  commit of every git dependency.
- `mb-studio-render` builds the scene of one page of a v6 document (story
  E4-04), the one drawing of the page that the backends of E4 are to draw:
  `scene::build_page(document, page, profile, options)`, with `model`,
  takes the output profile itself, which need not be the document's, and
  `scene::build_page_by_id` takes its id. It returns a `PageScene` in
  micrometres, its size, trim, bleed, dpi, background and items in paint
  order, one group per element drawn (two or more for an element that
  zones clone), each with the element's index: the unit every backend
  composites, once, at the element's alpha, as v5 and the canvas do.
  Shapes keep their kind (rectangle, ellipse, triangle, line, path),
  images their resource, fit, crop in permille and raster hint, and a 3D
  box its filled faces and then its outline, as the canvas draws it. Paints
  are resolved as the projection resolves them, but a colour keeps its
  alpha and a spot swatch's colour its spot name and role, and the
  background may be any paint. Visibility and locking follow the groups,
  and opacity multiplies down an element's 32 nearest groups into its
  alpha, truncated as v5 truncates it: v5 reads no group's opacity past the
  32nd, nor does the canvas. A v6 group is never composited. Each group's
  visibility, locking and zone are worked out once per page, so the work
  grows with the page's elements however deep its groups nest. A profile's
  `printableBounds` outside the page is refused for every page, so for a
  page of a zone batch too, which E3-04 left unchecked, and a page of more
  than 10,000 placements with `scene.limit`. Every length and coordinate of
  a scene, copied from the document or computed, is a whole number of
  nanometres no further from 0 than `scene::MAX_COORDINATE`, 10^12 µm (a
  thousand kilometres), so a scene's JSON form reads back exactly, even
  from a document `validate` refuses. A page with a value past it is
  refused with `scene.out_of_range`, which a valid document reaches only
  through a path whose points lie that far outside its box, since the
  schema bounds no path coordinate. What the scene does not draw yet is a
  typed error of its own (`scene.shape_pending` for polygons and stars,
  `scene.svg_pending`, `scene.code_pending`, `scene.text_pending` and
  `scene.text_path_pending`) until the story that draws it, never
  `project.unsupported`; `scene::build_page_partial` and
  `scene::build_page_partial_by_id` build the rest and list what they left
  out. `fixtures/scene/` holds the scene of every page of the 18
  converted goldens and the five valid documents, which `tests/scene.rs`
  and `tests/scene_corpus.rs` compare and `UPDATE_SCENES=1` writes. No
  backend draws a scene yet, so no output, record or golden changes, and
  the WebAssembly engine does not call the scene: the Studio module keeps
  its raw size and the PDF module its bytes.
- `mb-studio-render` has a `pdf` feature, which adds krilla 0.8.2 without
  its `simple-text` feature and with `raster-images` (story E4-02), and the
  Studio module's `studio` feature turns it on. The workspace's
  `[patch.crates-io]` takes `krilla` from the MakersBrain fork
  (`https://github.com/MakersBrain/krilla`, branch `makersbrain/overprint`,
  commit `cff03cf`), which is krilla 0.8.2 plus spike S4's patch:
  `Surface::push_overprint(fill, stroke)`, ended with `pop`, writes `/op`,
  `/OP` and `/OPM 1`, so that a spot colour overprints the inks under it.
  The fork's krilla takes no other crate from its workspace. The fork has no
  test of its own: `tests/separations.rs` writes a page with krilla, a
  process band under a spot fill and a spot line that overprint it and a
  spot fill that knocks it out, and reads back Ghostscript's `tiffsep`
  plates, which keep the band under the overprinting spots and lose it under
  the other; it fails without the `push_overprint` call. No code calls
  krilla yet, so the Studio module carries none of it: 3,452,021 bytes raw
  and 974,901 brotli, from 3,452,078 and 974,606 on main (`npm run build`
  from git archives, so with the build stamp `unknown`). The few hundred bytes come
  from features krilla turns on in crates the module already has
  (float-cmp's `num-traits` and `ratio`, smallvec's `const_new` and
  `write`, memchr's `default`). The PDF module does not change. krilla adds
  pdf-writer 0.15, subsetter 0.2.6, write-fonts 0.48, xmp-writer 0.3,
  tiny-skia-path 0.12, gif 0.14, imagesize 0.14 and ryu to `Cargo.lock`;
  its skrifa 0.42 and read-fonts 0.39 are the versions hayro already uses.
  Once code calls krilla, the Studio module carries two copies of the font
  readers: krilla's read-fonts 0.39 and skrifa 0.42, and the parley fork's
  read-fonts 0.47 (without its `system` feature, parley brings no skrifa).
  While the fork is patched in, the `.crate` archive, which resolves
  crates.io's krilla, has no PDF export: CI and the release test it without
  `pdf`, as without `text-layout`, turning `pdf` on there stops the build
  with a message that names the fork, and the release notes say so.
- `crates/mb-studio-render/tests/thermal_identity.rs` holds the thermal
  bytes of the corpus to today's records through whatever print path draws
  them (story E4-16). Each page is drawn through one function,
  `thermal_page(document, page)`, which returns the packed mono page or the
  error text; today it is the v6 path of `renderMonoPageV6`, the projection
  onto v5 and the v5 renderer through the golden's thermal profile at its
  dpi, and story E4-17 points it at the scene. The page of each of the 18
  converted goldens is held to its `.thermal.json`: the `v6` raster where
  the record has one, which the v6 path prints on purpose (`images` and
  `image-crop-small`), the `editor` raster otherwise; which goldens have one
  is read from the records. The 284 records of
  `fixtures/thermal-plan/records.json` whose documents all have a v6
  conversion are replayed from those pages as `tests/thermal_plan.rs` plays
  them, whose case list and planning step move to
  `tests/support/thermal_plan.rs` so that both tests run the same code: 266
  against `records.json`, head rasters and plan or the error text (127 hold
  an error), and the 18 of `images` and `image-crop-small` against
  `fixtures/engine-print.json`, the plan or its error text (6 hold an
  error), with their inputs against `records.json`. The 113 records whose
  documents have no v6 conversion are named as not compared. The new
  `fixtures/engine-scene.json`, written with `UPDATE_SCENE_RECORDS=1`, holds
  what the current path gives: each page's dither, size, black dots and
  SHA-256, each compared record in `records.json`'s form, and the names of
  the records not compared; today it equals its references. The new
  `fixtures/rebaseline-e4.json` lists the pages and records allowed to
  differ from their reference, each with its causes (`outline-text`, and
  `qr-unfitted`, `drawing-96dpi`, `image-cover` and `image-crop` for causes
  (a), (c), (e) and (f) of decision 3 of the E4 stories) and the dots that
  differ; it is empty, and story E4-22 fills it. While the projection path
  exists beside `thermal_page`, the test runs both, and for each page they
  draw differently it names the element kinds on the page, counts the dots
  that differ and writes a before and an after PNG to
  `target/tmp/thermal-identity/`. Three tests of the file turn one dot of a
  golden's page over, change a record's model or call, and break the list,
  and check that each fails with the page's or the record's name. The
  corpus is read through `tests/support/corpus.rs`, which
  `tests/thermal_plan.rs` and `tests/scene_corpus.rs` now use too, so that
  E3-46's move to `fixtures/v6/corpus/` changes the paths there alone. The
  crate archive leaves the test out with the other tests that need
  mb-printer-core. No record, golden, output or module changes.
- `tools/convert-v5` converts a line the SDK drew itself whose box has a
  height as the line it printed (story E3-52 of mb-studio's editor stories).
  The SDK draws a line along its box's diagonal, from the top-left corner to
  the bottom-right one, while the editor and v6 read a line as the segment
  across the middle of its box. So such a line is written as that diagonal,
  in a box of no height (1 or 2 micrometres, so the centre stays exactly)
  about the same centre, as wide as the diagonal is long and turned by the
  box's rotation plus the diagonal's angle, with mb-studio's own arithmetic,
  so the converter and the editor write the same box. Group boxes are fitted
  to the line so read. Four goldens change, `colours`, `common`, `elements`
  and `media-continuous-fit`, and three of them print a `v6` raster with the
  reason, the same place with other dots (27, 22 and 10 dots fewer);
  `common`'s two such lines print nothing. `fixtures/engine-print.json` now
  records the plans of the 76 records of the five goldens with a `v6`
  raster, `fixtures/engine-v6.json` the three rasters and one
  `projectForPrint` call, and `wasm-node-equivalence.cjs` counts 208 and 76
  records. `mb_studio_render::project` writes a line as the editor now
  writes it: a line v5 draws itself in a box of no height about the same
  centre, so a v6 line whose box has a height prints the segment across its
  middle, not its diagonal; and a drawn line (dashed, dotted, or with a
  round or square cap) whose box has no height in a box as tall as its
  stroke, so the stroke prints whole rather than cut to one dot. resvg draws
  a drawing at the size it declares, at 96 dpi, and draws an outline no
  wider than one such pixel (0.2646 mm) as a faint hairline, which so thin a
  box loses; such a line's drawing declares 8 times its size, or more for an
  outline under 0.034 mm, and prints whole rows where the renderer places
  its box, as for a solid line of that width, as mb-studio's writer does
  (`drawingScale`). The converter reads a drawn line mb-studio saved with no
  height in its editor state, whose drawing it put in a box as tall as the
  outline, as the editor does (`drawnLineBox`): in the box of no height
  through the middle of the drawing's box, so the projection draws it as the
  editor printed it, dot for dot (`fixtures/edited-lines`). A drawn line
  another writer saved in a box of no height with its drawing that size,
  which v5 printed as a hairline or not at all, prints its outline whole in
  v6; no corpus file has one. The page scenes of the four goldens
  (`fixtures/scene/corpus`, which `UPDATE_SCENES=1` writes) hold the lines
  so read: each in its box of no height, turned about its centre. E4-16's
  `fixtures/engine-scene.json`, written again with `UPDATE_SCENE_RECORDS=1`,
  holds the three pages that change, `colours`, `elements` and
  `media-continuous-fit`, and the 42 records that print them; of its 284
  compared records, 208 are held to `records.json` and the 76 of the five
  goldens with a `v6` raster to `fixtures/engine-print.json`. No other
  recorded output changes. When mb-studio re-pins past this change, its
  tests count these records.
- `mb-studio-render`'s scene draws barcodes and QR codes (story E4-08). A
  code's element group holds one more group, whose new `code`
  (`scene::Code`) carries the code's kind and data as the materialized
  document holds them, a barcode's symbology and human-readable flag and a
  QR code's error correction, quiet zone and fit, for the SVG backend's
  markers (story E4-29). It holds the modules, one shape of the new
  `Geometry::Modules`, a grid of edges and rows of dark cells in the code's
  colour, and a barcode's human-readable line, `BitmapText` cells of the
  built-in bitmap face. In a scene with a dpi every edge lies on a whole
  dot where v5 draws it, from v5's placement of the box: a barcode's
  whole-dot modules, centred, its bars 10 dots short of the box's bottom
  and its line set as v5 sets it; an unfitted QR code's whole-dot modules,
  centred; a fitted QR code's edges snapped as the editor's print drawing
  snaps them, on the white square v5 pastes that drawing in when the code
  is upright. Without a dpi a code fills its box, as the SVG export draws
  it. The bars are v5's encoders and every QR code has the npm package's
  matrix (decision 3 (a)): both move to a crate-private `codes` module that
  the v5 renderer, the projection and the scene share, so the `model`
  feature now takes `barcoders`, `qrcode` and `font8x8`.
  `scene.code_pending` goes; `scene.barcode`, `scene.qr` and
  `scene.qr_too_small`, whose new `SceneError::dots` gives the dots the
  code needs, refuse what cannot be drawn. The scene fixtures of the eight
  pages with codes change at their codes alone: corpus `atelier-products`,
  `common`, `elements`, `example-label`, `product-label` and `template`,
  and valid `label-thermal` and `price-tags-batch`. The new
  `tests/scene_codes.rs`, and `tests/scene_corpus.rs` for the corpus, draw
  a scene's codes to dots, as the dots backend is to draw them, over the
  page v5 prints without them:
  `atelier-products`' fitted QR code gives its record's bytes, every corpus
  code gives v5's dots but in the cells where an unfitted code's npm matrix
  is not the `qrcode` crate's (`common`'s `qr-zone` and `elements`' `qr-l`
  and `qr-m`, which story E4-22 re-baselines once E4-17 prints the scene),
  and so does a sweep of symbologies, boxes, colours, opacities and dpis.
  No backend draws the scene yet, so no output, record or golden changes;
  the Studio module goes from 3,452,021 bytes raw and 974,901 brotli to
  3,451,988 and 975,098, and the PDF module keeps its bytes.
- `mb-studio-render` lays out text with parley (story E4-09): the `layout`
  module, with `text-layout`, which now also takes `model` and wuff.
  `layout::TextEngine::lay_out` lays out a v6 story in a frame's width, one
  parley layout per paragraph, from the document's font resources (TrueType,
  OpenType, WOFF and WOFF2, read from the resource store or the document's
  `dataBase64`) in a font collection with no system font. It returns each
  paragraph's lines, clusters and glyphs in micrometres, with UTF-8 and
  UTF-16 ranges, the justified word spacing of each line and the character
  a line that wraps at a soft hyphen draws (U+2010, else U+002D, else none),
  enough for the editor's per-cluster table of E4-14 without a second
  layout. Paragraphs keep their own `align` and `lineHeight`; without a line
  height, lines are one size apart, as v4 laid them out. Lines break with
  `overflow-wrap: anywhere`, two or more soft hyphens in a row count as one,
  and a character the run's face lacks draws its `.notdef`, with no
  fallback to another font or to another face of a collection, which lays
  out as its first face, as v5 draws it. The document's own `dataBase64`
  must have its resource's hash. A WOFF or WOFF2 file whose headers claim
  more than 50 MiB is refused before wuff decompresses it, by a check of
  the headers in the crate's `woff` module, which v5's unwrapping can share.
  Each engine keeps a bounded cache of paragraph layouts, so a keystroke
  lays out one paragraph. Errors are typed (`resource.missing`,
  `resource.hash_mismatch`, `layout.*`) but not yet in
  `fixtures/engine-errors.json`, since no export lays text out. Spike
  S2's 200 frames keep S2's lines and widths bit for bit
  (`fixtures/layout/`), and the crate archive leaves the module, its test
  and its fixtures out. The WebAssembly engine does not call the module, and
  the Studio module carries none of it, but its code generation shifts: it
  is 3,453,274 bytes raw and 975,781 brotli, from 3,452,719 and 975,544 on
  main (`npm run build` with the build stamp `unknown`, before and after).
  The PDF module keeps its bytes.
- `mb-studio-render`'s scene draws images and placed SVGs (story E4-07).
  An image is an `Image` of its resource with its size in pixels from its
  header (`pixels`), its `source`, the document's crop in those pixels
  exactly, and its `target`, where its fit as written places the source in
  the element's box: each crop edge lies at its permille of the image, a
  whole number of thousandths of a pixel, where the projection rounds it to
  whole pixels, and `cover` covers the box, which the projection draws as a
  stretch. Its alpha and raster hint travel with it. The permille `crop`
  and the `Crop` type go. `scene::ImageCache` decodes a PNG or a JPEG once
  per resource hash into 8-bit sRGB with straight alpha, for the backends
  that draw pixels; the scene reads headers only, and an image of more than
  25 megapixels (`scene::MAX_IMAGE_PIXELS`) is refused from its header with
  `scene.image_too_large`. A placed SVG becomes the items of its usvg tree,
  never a raster: paths as shapes (an outline under a transform that does
  not scale evenly as the filled shape it covers), gradients as the new
  `Paint::Axial` and `Paint::Elliptical`, laid out on the page, clip paths
  as `Clip::Path`, `Clip::Union` and `Clip::Intersection`, a group's
  opacity as a nested group's new `opacity`, which composites its items as
  SVG, the canvas and v5 do, and embedded PNG and JPEG images as images
  whose bytes the scene holds (`PageScene::embedded`), all contained in the
  element's box and clipped to where the SVG lands. `Stroke` gains
  `dashOffset` and `miterLimit`, 4 unless an SVG sets it. What the scene
  cannot draw as vectors in every backend, text (usvg is built without
  text, as v5's resvg is), filters, masks, blend modes, patterns and
  embedded GIF and WebP images, it draws without and reports
  (`PageScene::leftOut`). An SVG that refers outside itself is refused as v5
  refuses it, with `scene.resource`, as is one that does not parse, and the
  scene parses with v5's `safe_svg_options`, so an `<image>` whose
  reference is not a data URL is never read. A page's
  placed SVGs draw at most 1,000,000 path commands and images
  (`scene::MAX_SVG_COMMANDS`) and nest at most 32 deep
  (`scene::MAX_SVG_NESTING`), past which `scene.limit`; bytes in neither
  the store nor `dataBase64` give `scene.resource_missing`, and
  `scene.svg_pending` goes. Every new length and coordinate is a whole
  number of nanometres within `scene::MAX_COORDINATE`; a placed SVG's
  points, which usvg computes in `f32` with the platform's `atan2`, `sin`
  and `cos`, may lie 1 nm apart in a wasm32 and a native scene. The
  `scene` module needs `v5` beside `model` now, as `project` does, and so
  does the `codes` module of story E4-08: `model` no longer takes
  `barcoders`, `qrcode` and `font8x8`, which the scene takes from `v5`, so
  a model-only build compiles none of them. The scenes of the pages
  with images or placed SVGs change in `fixtures/scene/` (`common`,
  `elements`, `image-crop-small`, `images`, `media-continuous-fixed`,
  `media-rectangle`, `product-label` and `resources` of the corpus,
  `label-thermal` and `shape-sampler-sheets` of the valid documents). No
  backend draws the scene yet, so no thermal record, golden or output
  changes, and the WebAssembly engine does not call the scene: the Studio
  module, which holds none of the scene, grows 510 bytes raw, 3,453,943
  from 3,453,433 on main, where v5's external-reference check moves into a
  function the scene shares (`v5::resources::refers_outside`), and the PDF
  module keeps its bytes (`npm run build` from git archives, each stamped
  with its own commit, which alone moves the brotli size by some 600
  bytes: 976,124 from 976,073).
- `mb-studio-render` fits a story in its text frame (story E4-10):
  `layout::layout_frame` lays the story out in the frame's content box, its
  box less `inset` on each side, clamped at 0 so that an inset past the
  middle lays out at width 0 and `layout.out_of_range` stays unreachable
  from a document. `word-wrap` and `auto-height` wrap; `no-wrap`, `clip`
  and `shrink-to-fit` lay out one line per paragraph, as the canvas does
  and v5 does a text with runs, so a label set to shrink keeps its one
  line, and shrink-to-fit never wraps (decision 14 of the E4 stories; v5
  draws a text without runs on one line, its line feeds included; no
  corpus frame has one). Every mode but `auto-height` keeps the lines
  whose baseline lies in the content box, and always the first, and is
  drawn clipped to its box, as v5 keeps them; `auto-height` keeps every
  line and is as tall as its story plus both insets. `verticalAlign`
  places the kept lines. Shrink-to-fit bisects the largest scale in
  permille, at most 1000, in at most 11 layouts, measuring each without
  reading it back, stopping a failing one at its first paragraph that does
  not fit, and keeping each measured paragraph's fit in a cache of fits
  beside the paragraph cache, with bounds of its own so that it never
  pushes a layout out, so a frame laid out again lays out nothing. A story
  fits when its lines are as narrow as the content box, none is dropped,
  and its text height, each line's text its largest size centred in its
  line box, is as short as it; one line fits by its size, as v5 fits a
  text without runs and the canvas fits every text (decision 16 of the E4
  stories), so "Mug" at 4 mm with a line height of 1200 keeps its size in
  a 4 mm box, where fitting the line box would have shrunk it to 833
  permille. A 5,000-word story of 50 paragraphs shrinks into an A6 frame
  in 29 ms in a release build, which the test checks in release builds
  only; the search stays a bisection without a closed-form first probe
  (decision 15). `FrameContext::scale` lays a shrink-to-fit frame out at a
  given scale in one layout, the editor's fallback for a frame whose
  search misses the keystroke budget (mb-studio's E4-40 record).
  `FrameLayout::metrics` gives mb-studio's `TextMetrics`: the kept lines,
  the height, `overflows` (a line dropped, the story shrunk, or a kept line
  wider than the clip) and the scale. On S2's 45 shrink-to-fit frames the
  scale is S2's closed form rounded down to a permille, and v5's dot
  stepping shrinks the same 24 frames to less than one dot below it; on
  nine one-line frames bound by their height, at line heights of 1000 to
  1200, v5's size is within one dot of E4-10's (`fixtures/layout/frames/`,
  with the layouts of a page of every overflow mode at every vertical
  alignment, which story E4-12's scene fixtures draw). No backend draws
  text yet, so no output, record or golden changes, and
  `fixtures/rebaseline-e4.json` stays empty. The Studio module, which does
  not call the layout, keeps its 3,456,158 bytes raw and differs from
  main's in four bytes only, line numbers of `v5/render.rs` that its panic
  locations carry, which move its brotli size from 976,262 to 977,123
  (`npm run build` of each tree's git archive, build stamp `unknown`, with
  E4-05 merged); the PDF module keeps its bytes.

- The scene draws every shape kind with the geometry mb-studio's canvas
  draws (story E4-05). Polygons and stars are drawn, with the corners the
  canvas's `shapeVertices` computes (the first at the top centre, 3 to 24 of
  them, each varied from its seed), as a `Geometry::Polygon`, or with
  rounded corners as a `Geometry::Path` of quadratic corners;
  `scene.shape_pending` and `SceneErrorCode::ShapePending` are gone. The
  projection's drawings take their corners from the same function, so the
  scene and the print draw the same corners, with libm's sines and cosines
  natively and in WebAssembly. A rectangle's radius is the document's, at
  most half the shorter side of its box. A line is the segment through the
  middle of its box, whatever its cap, dash or height, as the projection and
  the canvas draw it (decision 4 of the E4 stories, changed on 2026-12-29).
  An outline 0 wide is left out, and a shape with neither a fill nor an
  outline leaves its element's group empty. `Shape::outline` gives the path
  every backend fills and strokes, as the canvas draws each kind: a
  rectangle's and an ellipse's inside the box by half the outline's width,
  the rectangle's corners at most half the inset box across and down as SVG
  draws a `rect`, and nothing when the outline is as wide as the box; a
  triangle's, polygon's, star's, line's and path's centred on its edges; and
  for a code's `Geometry::Modules`, which is only filled, a rectangle for
  each run of dark cells in a row. `Shape::fill_rule` gives its fill rule,
  and a backend strokes the path with the outline's `Stroke::miter_limit`,
  `scene::DEFAULT_MITER_LIMIT` (SVG's 4) for every shape of the document, as
  the canvas strokes it. The schema's `line` has a description that says so:
  writers write a line in a box of no height, and a box with a height draws
  the same segment (`schema/studio-v6.md`, "After the workshop", 8, with a
  row of its v5 table for a v5 line whose box has a height); `generated.rs`
  carries it as the doc comment of `Element::Line`, and mb-studio's
  generated types take it at their next re-pin. `fixtures/v6/sampler/` holds
  a shape sampler, every kind with solid paints, whose scene
  `fixtures/scene/sampler/` holds and `tests/scene_shapes.rs` checks, with
  its polygons' and stars' corners as mb-studio computes them in Node, and
  holds a line's segment to the middle of the box the projection writes. The
  scenes of `common`, `elements`, `shapes-drawn`, `leaflet-a5` and
  `shape-sampler-sheets` change only where their polygons and stars are now
  drawn. No backend draws a scene yet, so no output, record or golden
  changes. The Studio module, which does not call the scene, goes from
  3,455,798 bytes raw and 977,070 brotli to 3,456,190 and 977,013, and the
  PDF module keeps its 3,496,034 bytes raw (`npm run build` from git
  archives of main at 58d8af2 and of this change, each stamped with its own
  commit, which alone moves the brotli size by a few hundred bytes).
- A valid v6 document that the v5 code cannot draw yet is refused with the
  new code `render.unsupported` (story E3-21), "This design is valid, but
  part of it cannot be previewed or printed until a later update draws
  it.", where it was `document.invalid`, "The label document is invalid.",
  which reads as if the file were broken: a stroke or a page background
  that is not a solid paint, a text frame with an inset, justified text, or
  a paragraph whose alignment or line height differs from its story's
  defaults. `details.field` is the element, such as `/pages/0/elements/3`,
  or the page's background, `/pages/0/background`. `renderPage`, `measure`,
  `exportDocument`, `renderMonoPageV6` and `projectForPrint` give it alike
  (`tests/engine_v6.rs`, one case of each kind). A reference to nothing
  stays `document.invalid`, and the projection's own code
  (`project.unsupported`) does not change. `fixtures/engine-errors.json`
  lists 52 codes, `render.unsupported` at index 51 after
  `export.unsupported`, with a case of `renderPage` on justified text;
  E4-14 adds E4-09's `layout.*` codes after it. When mb-studio re-pins past
  this change, it adds `render.unsupported` to `STUDIO_ERROR_CODES`, at
  index 51, and its previews show the message. The Studio module goes from
  3,455,766 bytes raw and 976,411 brotli on main to 3,456,157 and 977,135;
  the PDF module, which shares the error codes, from 3,496,034 and
  1,328,364 to 3,496,167 and 1,328,350 (`npm run build` from git archives
  of main at 58d8af2 and of this change, with the build stamp `unknown`).
- `mb-studio-render`'s scene lays out gradients and patterns as mb-studio's
  canvas lays them out, and draws its dashes (story E4-06). The builder
  turns the document's linear gradient into a `Paint::Axial` between two
  points of the page and its radial gradient into a `Paint::Elliptical`,
  both padded past their ends, so that no backend needs the element's box or
  the canvas's rules; `Paint::Linear` and `Paint::Radial` are gone. Every
  kind but a path reads a gradient as the canvas's CSS background of its
  box: a `linear-gradient` that points up at 0 and turns clockwise, from the
  perpendicular through one corner of the box to the one through the
  opposite corner, and a `radial-gradient(circle)` from the centre to the
  farthest corner. A path reads it as the canvas's SVG gradient of
  `objectBoundingBox` units in the box its geometry spans, turned in that
  box's unit square, and a radial one as the ellipse inscribed in that box,
  as the projection's drawings print it. The page's background is laid out
  in its bleed box. A pattern holds a `Tile` in place of its scale: where
  one tile lies, its side (the scale within 0.5 and 20 mm), and its marks,
  the foreground of one tile of the canvas's CSS background over the
  background colour: dots at least a CSS pixel in radius from the box's
  top-left corner, and diagonal stripes and the grid from its bottom-left
  corner. An outline's paint is laid out as its fill's, so a gradient or a
  pattern outline is drawn as such where the canvas draws one colour
  (E3-11's limit). Colours between two stops are mixed with straight alpha,
  as SVG and PDF mix them, and a stop that lies before an earlier one is
  moved onto the largest offset before it, as CSS and SVG move it, so that
  every gradient's offsets run in order. Dashes stay the canvas's, in
  micrometres, whatever the width, from the start of each subpath. The shape
  sampler gains a page, `paints`, with 64 gradient, pattern and dash cases,
  whose scene `fixtures/scene/sampler/` holds and `tests/scene_paints.rs`
  holds to the canvas's CSS and SVG rules, written out again from their
  specifications, at points across each box (`schema/studio-v6.md` describes
  it). The scenes of `shapes-drawn`, `leaflet-a5`, `shape-sampler-sheets`
  and `sticker-print-and-cut` change only in their gradients and patterns.
  No backend draws a scene yet, so no output, record or golden changes. The
  Studio module keeps its 3,456,190 bytes raw and goes from 976,698 bytes
  brotli to 977,259; stamped with main's commit, this change's module is
  977,400 brotli, its serde tables' function indices moved. The PDF module
  keeps its 3,496,034 bytes raw and 1,328,590 brotli (`npm run build` from
  git archives of main at f0d45ee and of this change, each stamped with its
  own commit).
- The scene draws text frames in outline faces (story E4-12). With the
  `text-layout` feature, a text frame is its story laid out in the frame by
  E4-10's `layout_frame`, from the document's fonts in the resource store or
  the document's `dataBase64`, and each line the frame keeps becomes one
  `GlyphRun` per glyph run of the line: the SHA-256 of its face's resource,
  its size and its glyphs' ids and origins in micrometres, rounded to whole
  nanometres, and the text its glyphs' clusters index, the line's text
  shared out among its runs, for a PDF's `ToUnicode`. A run's colour is its
  own, else the story's default, resolved from its swatch with the swatch's
  spot, else black, and every item carries the element's alpha. A run set
  italic in a document font whose `style` is `normal` is slanted by 213
  permille, as v5 slants it; a run in a document italic face is drawn as the
  face is. An underlined run is preceded by its rule, a rectangle `Shape` in
  its colour from the face's `post` table (a twentieth of the em thick where
  its thickness is 0 or less, and a tenth and a twentieth of the em without
  one), across its clusters up to its line's width, so not under the spaces
  a line ends with where it wraps, at least one dot thick in a scene with a
  dpi, as v5 draws it. A tab or another control character keeps its text
  and draws no glyph, where its face would draw its `.notdef`. Every text
  frame but an `auto-height` one is clipped to its box, as v5 clips text, in
  builds with `text-layout` and without (before, only `clip` frames were),
  so a one-line shrink-to-fit frame bound by its height keeps v5's size and
  its descenders are cut as v5 cuts them (decision 16 of the E4 stories);
  an `auto-height` frame draws every line, below its box when its story is
  taller, and turns about the centre of its box as the document gives it,
  as v5 and the canvas turn it. `SceneOptions::text` lends the scene a
  `TextEngine` whose faces and paragraph cache serve the next scene too;
  without one, or with one already borrowed, the scene uses its own.
  `SceneErrorCode::Layout` carries the layout's error, with its font and
  run: its code is the layout's (`resource.missing`,
  `layout.font_unreadable`, ...), and `layout.bitmap_pending`, a story with a
  run in the bitmap face, is pending until story E4-11 for a story all in
  the bitmap face, and story E4-51 for one that mixes it with an outline
  face (decision 19 of the E4 stories). `scene.text_pending`
  is left to builds without `text-layout`, such as the crate archive's. A
  story that names no story is `scene.reference`. `scene::GlyphOutlines`
  draws a glyph run's outlines, placed and slanted, from the face's bytes as
  the layout read them (`TextEngine::face_data`), with the font model of
  read-fonts 0.47, the read-fonts the parley fork already brings, now a
  direct dependency under `text-layout`, so that every backend draws the
  same curves; no crate joins the tree. The layout registers a face without
  a `name` table, which fontique passes over, by giving it an empty one: the
  corpus's demo face, of the `text` and `resources` goldens, has none. Its
  tables stay where they are, one record further on, and the new table goes
  last, so the face grows by at most 32 bytes however its records share
  their tables; a face of 4,095 tables or more, too many for its header to
  count one more, or whose tables do not lie past their directory, is left
  as it is and refused as before (`layout.font_unreadable`).
  `fixtures/scene/frames/` holds the scene of E4-10's frames page, whose
  lines are the kept lines of its `layouts.json` (`tests/scene_text.rs`);
  the scenes of the corpus and of `label-thermal`, `leaflet-a5`,
  `price-tags-batch` and `sticker-print-and-cut` change where their frames
  are now clipped or drawn, and their bitmap frames now report
  `layout.bitmap_pending`. The crate archive, which cannot lay text out,
  holds the valid documents' scenes but their text frames' items to the
  fixtures. A red run is red in an RGBA render and in a PDF rendered by
  poppler, both written by test-only writers from the glyph outlines until
  stories E4-18 and E4-23. No backend draws a scene yet, so no output,
  record or golden changes. The Studio module, which does not call the
  scene, goes from 3,456,549 bytes raw and 977,108 brotli to 3,456,594 and
  978,135, its data laid out in another order, and the PDF module keeps its
  3,496,167 bytes raw and 1,328,736 brotli (`npm run build` from git
  archives of main at 32fe1ef and of this change, with the build stamp
  `unknown`).
- The schema's `paint` describes how a gradient and a pattern lie in their
  element: `angle` in the canvas's two readings, the radial gradient,
  straight-alpha mixing, the pattern's tiles and the range a scale is drawn
  in (decision 18 of the E4 stories). No document changes.
- The Studio module exports `measureText` (story E4-14),
  `Engine.measureText` as mb-studio's story E2-41 defined it: synchronous,
  for the canvas on the inline host, it takes the JSON of one text frame's
  `TextFrameRequest` (the frame, its story, the fonts the story names, the
  path of a frame on a path, the dpi, and a record with the document's
  derived columns, locale and date), never the document, and returns its
  `TextMetrics`. It checks each part of the request against its definition
  in the v6 schema (`model::check_definition`), the story against rule 4
  and its reserved `frames` (`model::check_story`), and the references
  inside the request; fills the story with the record as
  `template::materialize` fills it, its fields, then the derived columns
  in order (`template::resolve_derived` and `template::fill_story`); and
  lays the frame out with `layout::layout_frame` in a text engine the
  instance keeps beside its store, with the fonts' bytes from the store
  (`putResource`), so a keystroke lays out the paragraph it changes. Each
  line of `TextMetrics` gains its pieces (`layout::TextPiece`, spike S2's
  piece mode): its UTF-16 range, x and width in micrometres, its run's
  index, the line's word spacing, the hyphen a line that wraps at a soft
  hyphen ends with (U+2010, U+002D or none, from the face), `missing` for
  characters its run's face lacks, and `control` for control characters
  such as a tab, which the scene draws as nothing (story E4-12) and which
  are no longer `missing` (`ClusterFlags::CONTROL`); each of the last two
  forms a piece of its own, and a ligature that spans two runs stays in
  the piece of its first character. With a record, the result also holds
  the story laid out, which its offsets count in. A request takes a fixed
  `scale` for a shrink-to-fit frame (E4-10's fallback), and `table: true`
  adds the editor's table (task 6, `FrameLayout::table`): each kept line
  with its range, line box, baseline, x, width and paragraph, its clusters
  in visual order with their range, line, x, advance and flags, and the
  paragraphs the call laid out and took from the cache. `retainResources`
  drops from the engine each face whose resource leaves the store
  (`TextEngine::retain_faces`), as the faces are copies outside the
  store's ceiling. It rejects with `request.too_large`,
  `request.invalid_json`, `document.invalid` with the field in the
  request, the `template.*` codes, `resource.missing` at
  `/fonts/<i>/source/resource`, and four new codes after
  `render.unsupported`: `layout.font_unreadable` (index 52) and
  `layout.font_too_large` (53) at the font's source, `layout.out_of_range`
  (54) at `/scale`, and `layout.bitmap_pending` (55) at
  `/fonts/<i>/source/builtin` until story E4-11 lays out the bitmap face.
  `fixtures/engine-errors.json` has a case for each, whose fonts a case's
  new `puts` put into the store first, and `fixtures/engine-text.json`
  holds what `measureText` returns natively for E4-10's 20 fixture frames,
  whose lines are those of `layouts.json`, and for a missing character,
  soft hyphens in three faces, a justified paragraph, a record with
  derived columns, a fixed scale, a tab, a ligature across two runs and
  the editor's table; the Node and Chromium runs hold the module to both.
  Of the converted goldens' 40 text frames, the one in the corpus's
  stand-in face gives the lines `layout_frame` gives it, and the 39 in the
  bitmap face are `layout.bitmap_pending` until E4-11. At 4x CPU
  throttling in headless Chromium, over 10 page loads on an idle machine,
  `measureText` takes 2.20 ms at the p95 for the edited frame of S2's
  keystroke set, and 1.07 ms at the p95 to search each of S2's 45
  shrink-to-fit frames without a fixed scale, so the closed-form first
  probe of decision 15 is not needed; with control pieces and E4-12
  merged, on a machine loaded by other builds, 10 loads of the call
  without the table gave 3.43 ms and 2.22 ms, and runs alternating with the
  earlier build under the same load gave the same times; the call with the
  table is timed since decision 23, below (`scripts/perf_measure_text.mjs`,
  which CI does not run, and `s2/frames-keystroke.json`, S2's keystroke
  set, in `fixtures/layout/`). The Studio module, which now carries the text
  layout (parley, its shaper and its font readers), grows from 3,459,042
  to 4,808,215 bytes raw and from 978,636 to 1,386,892 brotli, within its
  ceilings of 6,100,000 and 2,000,000; the PDF module, whose error codes
  gain the four, goes from 3,496,167 to 3,496,554 bytes raw and from
  1,328,333 to 1,329,039 brotli (`npm run build` of each tree's git
  archive, main at 5019442, build stamp `unknown`).
- `mb-studio-render` keeps text in the built-in bitmap face on whole dots
  (story E4-11). `src/bitmap.rs` holds v5's rules for the face, which v5's
  renderer now calls and the scene and the text layout share, so that they
  cannot drift while v5 lives: sizes rounded to dots with a minimum of 8,
  the integer scale `size / 8` and at least 1, a cell of `8 x scale` dots
  plus the letter spacing, the cell's bottom as the baseline, a character
  outside ASCII taking its cell and drawing nothing, v5's breakers for a
  text without runs (by characters at white space, its line feeds
  included) and with runs (one paragraph per line feed), its kept lines,
  the italic slant of 213 permille, and its shrink-to-fit one dot at a
  time, which decision 16 of the E4 stories keeps: a text without runs
  steps its glyphs' scale down while it is wider than its box on one line
  or a glyph taller than it, and a text with runs steps every size down by
  a dot of the largest until its lines fit the box's width and their line
  boxes its height. It lives outside `src/layout/`, which the crate
  archive leaves out (decision 8), so that v5 and the archive build it;
  `src/bitmap/frame.rs` reads a v6 story and frame into it. v5's output
  does not change: the v5 tests, `tests/thermal_plan.rs` and
  `tests/thermal_identity.rs` pass unchanged.

  The scene draws a text frame whose every run is in the face as v5 prints
  it, in every build, with `text-layout` or without, laid out on whole dots
  in its content box, placed on dots as v5 places a box: its group holds
  a `BitmapText` per colour, scale and slant in v5's order of grey passes,
  each colour's Rec. 709 luma in the order the runs first use them.
  `BitmapText` gains `slant` (213 for an italic run), `rules` (its
  underlines, as `DotRect`s) and `clip` (its box in dots, its inset
  included, as decision 22 of the E4 stories clips every text frame,
  `DotClip`, open below for `auto-height`), which it carries whatever its
  overflow, as v5 clips every text frame, so the group of a frame in the
  face has no `Clip::Rect` of its own, which story E4-12 gives every other
  text frame but an `auto-height` one; its `cells` hold only the cells
  that light a dot and can show on the page (its bleed box in dots, or for
  a turned frame every dot its turn can bring onto it), as v5 draws
  nothing off its canvas, and `BitmapText::rectangles` gives the lit dots,
  slanted and clipped, as rectangles of dots for every backend to draw,
  passing over a cell outside the clip. A glyph that lights a dot and
  whose cell has more dots than the page, wherever it lies, is refused,
  `scene.limit`, as v5 refuses it (`render.too_large`), so that the work
  of a frame stays within its page. A story without runs is v5's text
  without runs; with runs, a paragraph's own alignment and line height
  apply, which v5 could not hold (the projection refuses them, E3-21), and
  `justify` sets left. The dots are the scene's;
  through a profile without a dpi, such as a `pdf` or `label-sheet` profile,
  the face is laid out at the dpi the canvas shows it at (decision 20 of the
  E4 stories): the document's default profile's (`defaultOutput`, or else
  its first profile), else its first `thermal` profile's, else 300, the dpi
  every output without its own is drawn at today. The scene then keeps no
  dpi of its own, so codes are drawn as story E4-08 draws them, each
  `BitmapText` carries that dpi's `dot`, and `SceneOptions::dpi`, when
  given, wins; no profile is refused for its dpi. A story that mixes the
  face with an outline face stays pending, `layout.bitmap_pending` with
  `text-layout` and `scene.text_pending` without: the `text` golden's
  stories `runs` and `runs-shared-face` and the `resources` golden's
  `shared-face` do, which story E4-51 lays out with parley (decision 19).
  Every frame in the face of the 14 goldens that have one, drawn from the
  scene to dots alone on its page and upright, gives the dots v5 prints for
  it, its opacity included (`tests/scene_corpus.rs`), and so do
  `label-thermal` and a sampler of 17 frames of every setting, cut by their
  boxes on each side (`tests/scene_bitmap.rs`, which the crate archive
  runs, and which checks each step of the dpi rule, a dpi given through a
  `pdf` profile, a glyph larger than the page and a story of 20,000
  lines, and holds the page's bounds to v5's: the characters the scene
  leaves out, replaced by spaces, leave v5's page unchanged at every edge,
  upright and turned, the cells it keeps reach each edge, a glyph as large
  as the page is drawn, and so is an underlined space larger than it).
  The scenes of those 14 goldens and of `label-thermal` hold the
  cells where they held `layout.bitmap_pending`, their groups without
  story E4-12's clip, and change nowhere else, but that the two frames in
  the zones of `groups` below its page, `zone-inherits` and `zone-own`,
  hold none.

  `layout::layout_frame` lays such a story out at the new
  `FrameContext::dpi` (`layout.bitmap_no_dpi` without one: the layout has no
  document to take a dpi from, and `measureText` refuses a built-in font
  without its request's `dpi` before it, E2-41), as v5 and the scene lay it
  out, in micrometres from whole dots: its paragraphs (a story without runs
  is one, whose lines break across its line feeds), lines, spans (face
  `bitmap-8x8`, its size the em its cells are drawn at, its descent 0), one
  cluster per character (`MISSING` outside ASCII) and no glyphs; its kept
  lines and vertical alignment; its scale, the kept scale or size over the
  unshrunk one in permille rounded down (`FrameContext::scale` is checked
  but not read); and `overflows`. `justify` sets the lines left, and the
  paragraph's `align` is `Left`. An `auto-height` frame is as tall as the
  larger of its box and its story plus both insets, as v5 measures it.
  `TextEngine::lay_out` refuses the face as before, and
  `layout.bitmap_pending` now means a story that mixes it with an outline
  face. Each of the 33 frames in the face whose cells the goldens' scenes
  draw (all but a hidden one and the two below the page of `groups`, the
  one set on a path included, which story E4-13 sets straight in its
  frame) lays out the cells its scene draws (`tests/layout_bitmap.rs`).

  `measureText` (story E4-14) lays a story in the face alone out at its
  request's `dpi`, with its pieces and the editor's table: of the
  converted goldens' 40 text frames, 37 give the lines `layout_frame` gives
  them, and the 3 that mix the face with an outline face stay
  `layout.bitmap_pending` until E4-51. In the table of such a story,
  `layouts` and `cached` are 0, as the text engine does not lay it out,
  and in one without runs every line reports paragraph 0 and a line feed is
  a cluster on its line, flagged a space in a frame that wraps; decision 21
  has E4-51 start a paragraph at each line feed (`docs/engine-api.md`).
  `layout.bitmap_no_dpi`, which the request's checks refuse first, would
  be `document.invalid` at `/dpi`, and the case of
  `fixtures/engine-errors.json` that mixes the faces takes the layout's
  new text. No backend draws a scene yet, so no
  output, record or golden changes, and `fixtures/rebaseline-e4.json`
  stays empty. The Studio module, whose v5 text now goes through the
  shared rules and whose text layout now lays the face out, goes from
  4,808,215 bytes raw and 1,386,892 brotli to 4,831,036 and 1,394,647; the
  PDF module keeps its bytes, 3,496,554 raw and 1,329,039 brotli (`npm run
  build` from git archives of main at 315bf39 and of this change, with the
  build stamp `unknown`).
- The scene sets a text frame with a `path` along the path element it
  names (story E4-13), as mb-studio's canvas sets it, an SVG `textPath`
  whose `startOffset` is the frame's offset. With `text-layout`,
  `layout::layout_on_path` lays the story out on one line, its line feeds,
  carriage returns, tabs and line and paragraph separators laid out as a
  space each, as Chromium lays them out in SVG text, and its alignment and
  paragraph settings ignored, as the canvas gives the `textPath` no
  `text-anchor`; it places each character, a cluster or a ligature's, its
  letter spacing included, from the offset, in permille of the path's
  length, so that the middle of its advance lies on the path, and the scene
  turns each glyph to the path's tangent there, in whole millidegrees: the
  new `scene::Glyph::rotation`, which the JSON form leaves out at 0 and
  `GlyphOutlines` turns each glyph's outline by. The path is measured along
  its curves, each subpath in turn, a move adding nothing and a close the
  line back to its start, by an adaptive five-point Gauss-Legendre rule
  (`scene/walk.rs`), each curve cut first where it turns along either
  axis, so that a cusp, or a turn back along its own line, ends a piece;
  it uses only operations IEEE 754 rounds exactly, and libm's arctangent,
  so that a native and a WebAssembly scene agree; `scene::path_length`
  gives a path element's length. A character whose middle lies past the
  path's end, on an open or a closed path, is not drawn, nor is its text or
  the text after it in its run, and `PathLayout::overflows` is set: text
  does not wrap round a closed path, as Chromium does not wrap it, and on a
  path without length nothing is drawn. One that a negative letter spacing
  moves before the path's start is not drawn either, but its text stays.
  The path's rotation turns the text about the centre of the
  path's box, and the path is drawn from the frame's origin when both lie
  in the same zone, so that a zone's clone of the frame follows the clone
  of the path; the frame's own rotation, box, inset, overflow and vertical
  alignment play no part, and its group is not clipped, as on the canvas.
  Runs keep their face, size, colour, letter spacing, italic and underline,
  and spaces are kept, as mb-studio's SVG export draws them; an underlined
  run is preceded by one `Shape` path of one quadrilateral per character,
  as Chromium draws a `textPath`'s underline. A story with a run in the
  bitmap face is set straight in its frame, as v5 prints it (E1 decision
  T8): one all in the face by story E4-11, in whole dots, and one that
  mixes it with an outline face clipped to its box and
  `layout.bitmap_pending` until story E4-51. A path that names nothing, or
  no path element, is
  `scene.reference`. `SceneErrorCode::TextPathPending`
  (`scene.text_path_pending`) is removed; in a build without
  `text-layout`, such a frame is `scene.text_pending`, as any text frame.
  `docs/engine-api.md` says that `measureText` still lays a frame on a
  path out in its box. `fixtures/scene/text-path/` holds nine frames along
  nine paths and where Chromium 156's `textPath` places each of their
  characters, measured in micrometre user units by its `chromium.html` and
  written by `scripts/generate_text_path_fixture.sh`;
  `tests/scene_text_path.rs` holds each glyph within 1 µm and 0.01 degrees
  of Chromium's start and rotation (at most 0.19 µm and 0.0008 degrees on
  these frames' 167 characters) and of the test's own walk of the path.
  The corpus's one frame along a path, in the `text`
  golden, is all in the bitmap face, so its scene no longer reports
  `scene.text_path_pending`: E4-11 draws it straight, a group without a
  clip of its own holding one `BitmapText` clipped to the frame's box on
  dots (decision 22), and `tests/layout_bitmap.rs` checks its cells with
  the other 32 frames in the face. No other scene fixture, output, record
  or golden changes, and the projection prints text along a path straight
  until story E4-17. The PDF module is byte for byte
  that of main at 3fc2967, 3,496,554 bytes raw and 1,329,039 brotli. The
  Studio module, which carries the text layout since story E4-14 but
  reaches neither `layout_on_path` nor the scene, keeps its 4,831,036 bytes
  raw and differs from main's in one byte, the line of a panic location in
  `layout/mod.rs`, whose module documentation this change lengthens:
  1,395,573 bytes brotli against 1,394,647 (`npm run build` from git
  archives of 3fc2967 and of this change, with the build stamp
  `unknown`).
- `measureText` returns `{ metrics, clusters }` (decision 23 of the E4
  stories, after story E4-14's review): `metrics` is the JSON of
  `TextMetrics` it returned before, except that with `table: true` its
  `table` holds the lines, `layouts` and `cached` and no clusters, and
  `clusters`, present only with `table: true`, is one `Float64Array` of six
  numbers a cluster in the table's order (start, end, line, x, advance,
  flags), each exact, x and advance the layout's `f32`; a story in the
  bitmap face gives its table's clusters the same way. Without the table
  the result is `{ metrics }`, no longer a string. In Rust, `measure_text`
  replaces `measure_text_json` and returns `MeasuredText` (`metrics` and
  `clusters: Option<Vec<f64>>`, with `TABLE_CLUSTER_STRIDE`), and the
  package's types declare `MeasuredText`. No layout, piece, line, error,
  thermal record or golden changes: on S2's 30 keystroke states the
  metrics without the table are the same text as before, and the table's
  lines and 121,590 cluster numbers equal the objects the module returned
  before, the lengths through `Math.fround`. There a keystroke with the
  table writes 4,052 characters of JSON beside a 32,424-byte array, where
  it wrote 55,492 (2,440 without the table). At 4x CPU throttling in
  headless Chromium, in rounds that load the page without the table and
  with it in turn, two sets of 10 rounds at a load average falling from 11
  to 3 gave the call with the table, its JSON parsed and its clusters
  taken, 2.70 ms and 2.64 ms at the p95, under the 6 ms of a keystroke,
  against 2.46 ms and 2.39 ms without it, the medians 0.15 ms and 0.13 ms
  apart (decision 23 measured about 0.2 ms); three earlier sets at load
  averages of 6 to 30 gave 5.36, 11.65 and 4.19 ms with the table, the
  second while the call without it took 4.92 ms.
  `fixtures/engine-text.json` keeps listing a table's clusters as objects,
  which the native, Node and Chromium runs compare with the numbers, the
  lengths through `Math.fround`, after checking that the JSON holds none;
  its description changes, and it gains the table of a story in the bitmap
  face. `scripts/perf_measure_text.mjs` loads its page without the table
  and with it in each round. The tests now hold the table in a centred
  frame aligned to its middle or bottom, and count the faces and font
  families `retainResources` leaves the text engine
  (`TextEngine::registered_families` and `mb_studio_wasm::text_engine_faces`,
  both hidden from the docs). The Studio module goes from 4,831,036 to
  4,831,086 bytes raw and from 1,394,647 to 1,395,044 brotli; the PDF
  module keeps its bytes, 3,496,554 raw and 1,329,039 brotli (`npm run
  build` from git archives of main at 3fc2967 and of this change, with the
  build stamp `unknown`).
- A piece of `measureText`'s result in the built-in bitmap face carries
  `bitmap`, what the canvas draws its cells with as the scene's `BitmapText`
  draws them (story E4-14 after decision 19 of the E4 stories): `dot`, the
  side of a dot in micrometres at the request's `dpi`, the scene's
  `BitmapText::dot`; `scale`; `advance`, the dots from one cell to the next;
  `slant`, 213 for an italic run; `underline`, the rule's thickness in dots,
  only for an underlined run; `x` and `baseline`, the piece's x and its
  line's baseline in whole dots, which the micrometres divided by the
  rounded `dot` miss by a dot far out at a high dpi; and `first` and
  `count`, where its cells are in the result's `cells`. As decision 23 holds
  the table's clusters, the cells cross beside the JSON: `measureText`
  returns `{ metrics, clusters?, cells? }`, `cells`, present when a piece is
  in the face, one `Uint8Array` of eight bytes a cell, each character's rows
  from font8x8, zeros for one outside ASCII, the pieces' cells in the
  metrics' order. In Rust, `TextPiece::bitmap` is a `layout::BitmapPiece`,
  `FrameLayout::bitmap` keeps a story's `BitmapCells` (its dot, its dpi, one
  `BitmapRun` a run and each cluster's rows), `MeasuredText::cells` is an
  `Option<Vec<u8>>` (`BITMAP_CELL_BYTES`), and the package's types declare
  `cells`; `text-layout` brings font8x8, already in the lock. Drawn from the
  content box placed on the scene's dots and clipped to the frame's box, the
  pieces of each frame in the face of the converted goldens light the dots
  of the scene's `BitmapText::rectangles` for that frame, built through the
  profile the canvas shows at decision 20's dpi
  (`the_bitmap_pieces_draw_the_dots_of_the_scene`, 32 frames), and so do
  those of frames the corpus lacks: a right-aligned `x` 300 mm out at 2400
  and 2364 dpi, underlined and slanted runs at scales 3 and 2 in two
  paragraphs, and frames with an inset that is not whole dots. The 3 stories
  that mix faces, `text.mbs.json`'s `runs` and `runs-shared-face` and
  `resources.mbs.json`'s `shared-face`, wait for story E4-51. `clusters` and
  the outline pieces do not change, and no layout, error, thermal record or
  golden changes. `fixtures/engine-text.json` gains a story with italic,
  underlined and spaced runs in the face, and, after the review of decision
  23's change, the editor's table of "mug שלום cup" in a face without
  Hebrew, whose clusters cross flagged right to left and missing (33 and
  37), which no call flagged before; it lists each bitmap piece's cells as
  arrays of rows, which the native, Node and Chromium runs compare with the
  bytes, and its description says so. `docs/engine-api.md` gives the scene's
  placement of a box on dots exactly, says that the scene leaves out the
  cells that cannot show on the page and that `layout.bitmap_no_dpi` never
  reaches the module, a `builtin` font without `dpi` being
  `document.invalid` at `/dpi` first, and bounds the difference between a
  piece's x and a cluster's by |x| rather than the frame's width. The 36
  corpus frames in the face take 12,962 characters of JSON and 2,616 bytes
  of cells, where they took 8,316 characters without `bitmap`. In headless
  Chromium at 4x CPU throttling, a keystroke in a story of 1,005 characters
  in the face, its request written and its JSON parsed, takes 0.88 and 0.91
  ms at the median in two sets of 6 rounds, where it took 0.72 and 0.74 ms
  before the pieces carried cells, and 1.40 and 1.50 ms with the cells in
  the JSON as first written. The Studio module goes from 4,833,099 to
  4,836,111 bytes raw and from 1,395,767 to 1,397,060 brotli; the PDF module
  keeps its bytes, 3,496,554 raw and 1,329,039 brotli (`npm run build` from
  git archives of main at 946573c and of this change, with the build stamp
  `unknown`).
- `mb-studio-render` writes PDF pages from page scenes (story E4-23):
  `backend::pdf`, with `model`, `v5` and `pdf`, writes each `PageScene` as
  one vector page at its physical size with krilla from the MakersBrain
  fork, its media and bleed boxes at the bleed and its trim box at the
  page. `write_pdf` writes a list of scenes and `PdfWriter` a page at a
  time; `PdfSources` names the document, the resource store and, with
  `text-layout`, the text engine whose faces the glyph runs are drawn
  from, else the document's fonts. Each element's group is drawn opaque
  and composited once at its alpha as a transparency group (decision 9,
  after E4-04's review), and a placed SVG's own opacity inside it; shapes
  are paths filled with their rule and stroked with their caps, joins,
  miter limit and dashes; gradients are shadings, with straight alpha
  between stops (E4-06), a radial one that repeats or reflects drawn with
  its stops laid out again, at most 64 times, as PDF's radial shadings
  only pad; patterns are their background and a tiling pattern; a union
  of clips is a soft mask. Each image is embedded once per resource hash
  for the whole document, a JPEG as its own bytes and a PNG without loss
  with its alpha as a soft mask, drawn whole and clipped to its crop.
  Bitmap text is the outline of its dots on the grid of its dpi, by bands
  of rows, 1/128 of a dot inside, so that poppler, rendering the page at
  that dpi without anti-aliasing, lights the dots v5 prints (decision 19).
  Glyph runs are filled as their outlines until story E4-24, and spot
  colours drawn as process colours until story E4-26. The same scenes
  give the same bytes: no creation date unless `PdfOptions::created` gives
  one, and a document id from the content; no `/ViewerPreferences`, which
  story E6a-01 decides. Errors are the internal codes `pdf.page_size`,
  `pdf.no_pages`, `pdf.resource_missing`, `pdf.resource` and `pdf.write`
  with the page's index, for story E4-28 to map; a page whose resources
  cannot be read is refused before it is begun. `tests/pdf_pages.rs`
  checks every page of the 18 goldens and `fixtures/v6/valid` with `qpdf
  --check` and `pdfinfo -box`, and holds poppler's render of it at 4
  pixels a millimetre to a render of its scene that the test writes as
  SVG for resvg, standing in for story E4-18's: where both are flat within
  4, and averaged over 5 by 5 pixels and matched to the nearest pixel
  within 64, over 16 on at most 5 % of the page (at most 2, 53.4 and
  3.8 % on the corpus with poppler 26.06). It holds the `groups` golden's
  overlap composited once, a placed SVG adding no image but those it
  embeds, an image drawn on ten pages embedded once, a JPEG's bytes and a
  PNG's pixels and alpha (`pdfimages`), the crop, on every side and on
  one, a page of the clips, transforms and paints no golden draws, each
  gradient and union also compared in its own box and the radial
  gradients' later periods at 20 pixels a millimetre, the determinism and
  the errors. `tests/scene_bitmap.rs` renders `label-thermal` and E4-11's
  sampler through a `pdf` profile without a dpi, at 203 dpi without
  anti-aliasing, to exactly v5's dots, and text 236 mm along a 300 mm
  label at 600 dpi to exactly its dots; unit tests hold the outline of
  bitmap text, rasterised with anti-aliasing, to its dots, inset and
  without a seam, and `tests/scene_text.rs` writes its red run's PDF with
  the backend. E4-02's writer in
  `tests/separations.rs` stays until story E4-26 writes separations. No
  fixture, scene record, thermal record or golden changes, and no PDF is
  committed. The PDF module is byte for byte main's at 50989da, 3,496,554
  bytes raw and 1,329,039 brotli. The Studio module, which builds
  `mb-studio-render` with `pdf` but reaches no backend, goes from 4,836,111
  to 4,836,463 bytes raw and from 1,397,060 to 1,398,936 brotli, two
  functions more and none of the backend's code or error texts (`npm run
  build` from git archives of main at 50989da and of this change, with the
  build stamp `unknown`).
- `mb-studio-render` writes SVG pages from page scenes (story E4-29):
  `backend::svg`, with `model` and `v5` and no fork, writes a `PageScene`
  as one SVG of the page, sized in millimetres, its `viewBox` the bleed
  box (`write_svg`, with `SvgSources` naming the document, the resource
  store, with `text-layout` the text engine, and the stored page whose
  template expressions the codes keep). Shapes are the SVG elements of
  their kinds with their fill rules, caps, joins, miter limits and dashes;
  gradients and patterns are in `<defs>` in `userSpaceOnUse` units at the
  scene's page-space points (decision 18), each gradient's stops split
  into eight as today's export splits them (E4-50), an ellipse that is no
  circle written as the unit circle and a `gradientTransform`; clips are
  clip paths, and a union holding an intersection or an even-odd path a
  mask, since librsvg reads the `clip-rule` of a clip path's first child
  alone. Each element's
  group carries the element's alpha as `opacity`, the compositing unit of
  decision 9 after E4-04's review, a colour's alpha its `fill-opacity`,
  `stroke-opacity` or `stop-opacity`, and a placed SVG's own opacity a
  `<g opacity>` inside it. Images are data URLs of their PNG or JPEG
  bytes, checked by their signature and encoded again, seen through a
  nested viewport over their crop in a group clipped to the same box, as
  Inkscape 1.4 does not clip a nested viewport, and defined once when
  drawn twice; a placed SVG is written as the scene holds it, never as its
  markup. Each
  QR code and barcode carries the `data-mb` markers today's export writes
  and today's import reads (`formats/svg-export.ts`, `formats/imports.ts`).
  Bitmap text is its dots at their size on the grid of its dpi, and glyph
  runs are their outlines until story E4-30. A round trim is not clipped,
  where today's export clips a round page to it: the bleed shows, as in
  the PDF, and a design tool keeps it. The same scene gives the same
  bytes, and each id begins with `mb-` and eight hex digits of the SHA-256
  of the page's own markup, so that two pages inlined in one document
  share none. Errors are the internal codes `svg.page_size`,
  `svg.resource_missing` and `svg.resource` with the element's index. The
  crate archive keeps the module; without `text-layout` it refuses a page
  with a glyph run. `backend::geometry` holds what both backends draw from
  (a path's box, the grid of bitmap text and its bands of rows, a radial
  gradient's ellipse), moved from the PDF backend unchanged;
  `layout::face_sfnt` and `scene::resource_bytes` are built without `pdf`.
  `tests/svg_pages.rs` holds resvg's render of every page of the 18
  goldens, `fixtures/v6/valid` and the shape sampler at 4 pixels a
  millimetre to poppler's render of the PDF backend's page of the same
  scene, which stands in for story E4-18's render and shares no code with
  this backend, within E4-23's tolerance (at most 3, 53.4 and 3.8 % on the
  corpus with poppler 26.06 and resvg 0.45.1), and checks every gradient's
  units and points against the scene; a page of the clips, transforms and
  paints no golden draws, with an image drawn three times and defined
  once and a cover image past its box, is held to it on the page and in
  each gradient's, union's and image's box; where Inkscape is on `PATH`
  (`MB_STUDIO_REQUIRE_INKSCAPE` makes it required; CI has none), its render
  of every page but the sampler's `paints`, whose dashed square's first
  corner Inkscape 1.4.4 fills, is held to poppler's the same way. It reads
  each code's group back with today's reader, written again in
  `tests/svg_pages/reader.rs`
  (today's reader takes one code per graphic, and refuses a barcode's
  drawn human-readable line and a fitted QR code's white square, which
  story E5-15's reader is to read), and holds every SVG, and those of
  hostile placed SVGs and code data, to an allow-list of elements and
  attributes with no script, no reference outside the file and no placed
  SVG's markup (`tests/svg_pages/safety.rs`). `exportDocument` writes
  `svg` in the Studio module: one page of at most one record, once, built
  through the profile with the module's text engine and store, its codes'
  template expressions from the stored page; a scene that cannot be built
  takes the projection's codes at the element. The PDF module, without the
  text layout, still refuses it with `export.unsupported`, and both refuse
  `cut`. `fixtures/engine-errors.json` loses its `svg` case, and
  `fixtures/engine-outputs.json` gains three SVG calls for the Node and
  Chromium runs; no golden, scene record or thermal record changes. The
  SHA-256 of its call "an SVG of a converted golden with every element
  type", whose page holds the Code 39 `MB-42`, is recorded with the fixed
  Code 39 table (see Fixed; `UPDATE_ENGINE_OUTPUTS`), and no other call
  changes with it.
  The Studio module, which now reaches `scene::build_page` and
  `backend::svg`, goes from 4,837,151 to 5,028,588 bytes raw and from
  1,397,974 to 1,460,590 brotli, within story E2-05's ceilings and under
  spike S3's trigger, with no new crate; the PDF module keeps its
  3,497,039 bytes raw and 1,328,623 brotli (CI's `npm run build` of main
  at a577589 and of this change at 41c5ec6, each stamped with its commit;
  local builds, stamped `unknown`, gave brotli sizes 590 to 1,227 bytes
  away from CI's).
- `mb-studio-render` lays out a story that mixes the built-in bitmap face
  with an outline face (story E4-51), which was `layout.bitmap_pending`.
  `layout_frame` lays it out with parley at the frame's dpi
  (`layout.bitmap_no_dpi` without one) as it lays out outline text: one
  paragraph per line feed, line breaking, alignment, line height,
  overflow, vertical alignment and shrink-to-fit, a bitmap run's size
  scaled with the others, then rounded to dots. Each run in the face is
  cut at the line break opportunities of its paragraph's text, as
  `parley_engine`, which the parley fork already brings and the workspace
  now patches by name too, analyses them, into inline boxes of whole
  cells by E4-11's rules; a piece wider than a frame that wraps is a box
  per character, so that a word in the face wider than the frame breaks
  between its cells as an outline word breaks between its clusters. Where
  the text has no opportunity between a box and the outline text beside
  it, a word joiner and the fork's line break override keep them
  together, and an outline character that a face without a joiner or a
  space shapes the joiner into keeps its glyph. In a paragraph with
  right-to-left text, each stretch of boxes stands between two
  left-to-right marks, so that it reads left to right in its order, and
  the paragraph takes the direction its own text gives it
  (`src/layout/mixed.rs`). A box counts as a span whose ascent is its
  cell's height and whose descent is 0. Each box's left edge and the
  baseline under it are rounded to the nearest dot of the content box;
  outline glyphs keep parley's x and move with the baseline, by less than
  half a dot, and the outline cluster before and after a box gives or
  takes the difference, so a line's clusters still tile it. The white
  space that ends a line's last box hangs past the line, as an outline
  line's does, set left, right, centred or justified. Each character in
  the face is a cluster of its own at its cell, in a span of the face, and
  `FrameLayout::bitmap` holds the cells of the runs in the face
  (`BitmapCells::runs` is now `Vec<Option<BitmapRun>>`, `None` for an
  outline run), so its pieces carry `bitmap` and the outline pieces do
  not. The engine keeps the cells and the paragraphs moved on dots of the
  last eight such frames it laid out, so that a frame laid out again from
  its cache reads neither again, and the runs in one font share its
  face's name. The scene draws such a frame with glyph runs for its
  outline runs and `BitmapText` for its runs in the face, in the order of
  each line, cells, slant and underline in dots, at the scene's dpi or
  decision 20's, clipped as a text frame is and to the frame's box on
  dots, the cells that show on the page only; each character draws v5's
  cell for its run at 203 and 300 dpi, and a bitmap run longer than the
  frame between two outline runs breaks only at its spaces. Story E4-29's
  SVG backend writes such a frame, its cells' dots and its outline text: the
  SVG of a mixed frame passes `tests/svg_pages.rs`'s `safety::check`, and
  resvg fills every dot its bitmap text lights and draws its glyph runs;
  `exportDocument` writes the `text` golden's page, its mixed frames drawn,
  as the crate writes it; and the corpus comparison of E4-29 now draws the
  mixed frames of the `text` and `resources` goldens, whose pages stay
  within E4-23's tolerance (38.2 and 53.4 at most, 1.9 and 0.8 % of their
  pixels; the corpus's maxima unchanged). The `text` golden's `runs` and
  `runs-shared-face` and the `resources` golden's `shared-face` build
  without a pending entry, and their scene fixtures change in those three
  frames alone; `measureText`'s pieces of the three light the dots of their
  scenes' cells, as do mixed frames 300 mm wide at 2400 and 2364 dpi, with
  underlined and slanted runs at scales 3 and 2, and with an inset. A
  bottom-aligned `x` 300 mm down at 2400 dpi, alone and mixed, holds a
  piece's `baseline` to its whole dots where the micrometres divided by the
  dot round to the next one (X04 of #49's review).
  `fixtures/engine-text.json` gains the editor's table of a mixed story, and
  the layout fixtures a subset of DejaVu Sans without a space, a word joiner
  or a mark (`dejavu-sans-no-space.ttf`). `layout.bitmap_pending` goes:
  `LayoutErrorCode::BitmapPending`, the Studio module's
  `layout.bitmap_pending` (index 55, which no code takes), its TypeScript
  code and its case in `fixtures/engine-errors.json`. `TextEngine::lay_out`
  and `layout_on_path`, which have no dpi, refuse a run in the face with
  `layout.bitmap_no_dpi`. Limits: a justified line does not stretch the
  spaces in the face; a line separator or form feed in a run in the face is
  a cell; in a paragraph with right-to-left text, a left-to-right mark of
  its own text has a break opportunity before it, and the white space that
  ends a line's last box does not hang. No thermal record or golden changes.
  The Studio module goes from 5,028,857 to 5,064,347 bytes raw (+35,490)
  and from 1,460,898 to 1,472,918 brotli (+12,020); the PDF module, whose
  error codes lose `layout.bitmap_pending`, goes from 3,497,039 to
  3,496,935 bytes raw (-104) and from 1,328,623 to 1,329,026 brotli (+403)
  (CI's `npm run build` of main at b10eca5 and of this change at b6a462c,
  runs 52581431776 and 52591577189, each stamped with its commit).
- A line feed starts a paragraph in a story without runs in the bitmap
  face (decision 21 of the E4 stories, story E4-51), as it does in every
  other story; v5 keeps it on its line. Each paragraph is laid out by v5's
  rules for a text without runs, wrapped alone or, in a frame that does
  not wrap, cut to the first characters that whole cells hold; an empty
  paragraph is one empty line; shrink-to-fit steps the scale down until
  the widest paragraph fits across and the lines fit down as decision 16
  has it. A story without a line feed is laid out dot for dot as before:
  every frame in the face without one, in the corpus, E4-11's sampler and
  `label-thermal`, prints v5's dots in every overflow mode. The line feed
  is no longer a cluster of the editor's table. E4-11's sampler frames
  that held a line feed and no runs hold a carriage return instead, and
  `fixtures/engine-text.json` changes in the editor's table of a story in
  the face, whose frame is six cells wide so that its second paragraph
  still wraps. No corpus document or record has the case.
- `mb-studio-render`'s PDF backend writes glyph runs as text in their fonts
  (story E4-24). Each run is shown in its face, a CID font (`Identity-H`)
  that krilla from the MakersBrain fork subsets and embeds once for the
  document, however many runs and pages draw it, with the `ToUnicode` map
  of the run's clusters (E4-12), so that a reader selects, searches and
  copies the text of the document's stories in outline faces, in the order
  the pages draw it. A glyph carries its cluster's text, a ligature's every
  character, less what it ends with that draws nothing: white space and
  control characters, such as a tab, and soft hyphens where no line breaks.
  A soft hyphen where a line breaks carries U+00AD, or "-" where it draws
  the face's U+002D, which the text's own hyphens draw too. krilla maps a
  glyph to the first text the document shows it with and writes
  `/ActualText` for the glyph shown later with other text, and for glyphs
  that share a cluster; a `.notdef` glyph carries no text the first time,
  as krilla writes no `ToUnicode` entry for glyph 0. Text in the built-in
  bitmap face, a barcode's human-readable line included, stays rectangles
  of dots (decision 19) and gives no text until story E4-52 lays invisible
  text over it (decision 24). The run's glyphs that turn alike and lie on
  one baseline are one text object, each glyph placed by its offset from
  the object's origin, the glyph furthest back, so no rounding adds up
  along a line; its last glyph moves the pen past the glyph furthest along
  by the farthest the face's glyphs reach (the `head` box), so that the box
  krilla gives the object, to which a translucent element's transparency
  group or a soft mask clips it, holds every glyph whole. A run set italic
  in an upright face is skewed about its baseline by the transform of its
  text object, as a skewed text matrix is; text along a path is positioned
  glyphs, a text object for each turn; colour is the run's fill and an
  underline stays the scene's shape.
- `font_embedding::FontEmbedding`, in every build with `model` or `v5`,
  reads a face's OS/2 `fsType` (X5): a face whose usage permissions are the
  restricted licence (`fsType & 0x000E == 2`; bit 0 is reserved, so 0x0003
  is restricted too) or that sets bit 8 (`0x0100`, no subsetting) or bit 9
  (`0x0200`, bitmaps only) is drawn in the PDF as the outlines of its
  glyphs, as E4-23 drew every run, and fonts of 0, 4 (preview and print)
  and 8 (editable) are embedded (spike S4's rule, `embeds_in_pdf`). So is a
  face krilla cannot read as the layout reads it or cannot subset: before
  the page that first draws a face is drawn, krilla writes the glyphs that
  page draws in it to a PDF that is dropped, and a face that krilla's font
  reader would read otherwise or that krilla would stop the export on,
  such as one with malformed `head`, `name` or `fvar` tables, a malformed
  table directory or malformed colour bitmap strike sizes, is not given to
  krilla, nor one that its first page draws a glyph past its glyphs in,
  which a malformed `cmap` or `maxp` can give. Should krilla refuse a face
  with a glyph only a later page draws, `write_pdf` writes the document
  again with that face as outlines; `PdfWriter::finish` fails with `Write`.
  A glyph past the face's glyphs that only a later page draws is shown as
  glyph 0. Not every malformed font is guarded against: some malformed CFF
  and CFF2 tables still stop krilla's subsetter as it writes the document,
  and colour bitmap tables malformed otherwise may stop krilla, which story
  E4-28 is to recover from.
  `PdfWriter::finish` and `write_pdf` return a `PdfFile`, the bytes with
  its `PdfNotice`s: `FontOutlined` with the family of each document font
  whose face's licence forbids embedding it, and `FontUnembeddable` with
  the family of each whose face the PDF cannot embed, once, in the order
  the pages first draw it.
- `tests/pdf_pages.rs` now also holds every corpus PDF's fonts (`pdffonts`:
  each embedded, a subset, with `ToUnicode`, one for each face the glyph
  runs draw) and each page's text (`pdftotext -raw`, word for word, white
  space aside) to the text its glyph runs carry, in order
  (`support/drawn_text.rs`): the `text` golden's `embedded` story, the
  DejaVu Sans text of `leaflet-a5`, `price-tags-batch` and
  `sticker-print-and-cut`, and the outline runs of the mixed frames of the
  `text` and `resources` goldens (story E4-51), whose bitmap runs read as
  gaps. The render comparison of every corpus page passes with text. The new
  `tests/pdf_text.rs` writes E4-13's nine frames along paths, text along a
  straight path that rises by 30 degrees with italic words, and two pages of
  red, synthetic italic, underlined, turned, tabbed and wrapped runs as text
  and as outlines, from copies of DejaVu Sans whose `fsType` it changes in
  memory, and holds poppler's renders of the two alike at 300 and 600 dpi,
  where the first page moved by 0.1 mm or its italic run upright is not;
  holds the same of text at half opacity in frames of auto and of fixed
  height, in a group at half opacity and in a soft mask, two of them ending
  in a glyph that reaches past 1 em; reads the `ToUnicode` maps (`qpdf
  --qdf`) of text with a tab and with soft hyphens at breaks, in faces with
  and without U+2010, and finds no `/ActualText`; holds `fsType` 0, 4 and 8
  embedded, and 2, 0x0102 and 0x0200 outlines with the notice, all six in
  one document of two pages, which lists three fonts and the three families'
  notices in first-use order, and two families of one restricted face; holds
  faces krilla cannot read, draw or subset, with malformed `post`, `head`,
  `hhea`, `cmap`, `name` and `fvar` tables, table directories and colour
  bitmap strike sizes, and one whose first page draws the glyph its `maxp`
  count names, drawn as outlines with the unembeddable notice, and faces
  just inside each limit drawn as text; holds a face that krilla cannot
  subset with a glyph only a second page draws, drawn as outlines with the
  notice by `write_pdf` and refused with `Write` by a `PdfWriter`, and a
  glyph past the face's glyphs that only a second page draws, shown as glyph
  0 in a face that stays text; and holds a frame that mixes the bitmap face
  with an outline face to one subset font whose `ToUnicode` map holds the
  outline text alone. The new `tests/pdf_font_fuzz.rs` changes DejaVu Sans
  in memory at random from a fixed seed, 3,000 faces in one or two tables
  each, and exports each in a document of two pages through `write_pdf` and
  a `PdfWriter`, asserting that none of its faces panics the export, which
  holds for the malformed fonts the backend guards against and not for the
  CFF, CFF2 and colour bitmap tables above; environment variables set more
  tries, another seed and more faces for longer runs. The PDF export's
  subsetter and the glyph writer it uses are built without overflow checks
  in the dev and test profiles too, as in release, so that the tests meet a
  malformed font as the export does. No fixture, scene record or golden
  changes, and no PDF or font is committed. The PDF module keeps its bytes,
  3,496,935 raw and 1,329,026 brotli; the Studio module, which reaches no
  PDF backend yet, goes from 5,064,347 to 5,065,487 bytes raw (+1,140) and
  from 1,472,095 to 1,474,203 brotli (+2,108), with the notices and the
  export's new result (CI's `npm run build` of main at 2128957 and of this
  change at 48042e5, runs 52593992063 and 52628736130, each stamped with its
  commit).
- `exportDocument` returns an `ExportedFile`, `{ bytes, notices }`, where it
  returned the bytes (story E4-24, decision 23): `bytes` the file as a
  `Uint8Array`, and `notices` what the file could not keep as the document
  asks, each a `StudioNotice` in the shape of the wire error, `{ version:
  1, code, message, details }`. Its codes, `export.font_outlined`, "Text
  in {font} was turned into shapes, because the font does not allow
  embedding.", and `export.font_unembeddable`, "Text in {font} was turned
  into shapes, because the font could not be embedded.", for a font whose
  licence allows embedding but which the file cannot embed, such as one
  with malformed tables, have the family in `details.font` (at most 128
  code points), a value from the document, which an error's details never
  hold. In
  Rust, `export_document` returns `ExportedFile`, and `Notice`,
  `NoticeCode` and `NoticeDetails` are new, with `Notice::from_pdf` for the
  PDF backend's notices. Today's export writes the pages v5 prints, which
  embed no font, so its notices are empty until story E4-28 exports PDFs
  from the page scenes, and the SVG of a page has none until story E4-30.
  `fixtures/engine-errors.json` lists the notice codes under the new
  `noticeCodes`, apart from `codes`, and `fixtures/engine-outputs.json`
  records each export call's `notices`, which the Node and Chromium runs
  hold the module to; the package types add `ExportedFile`,
  `StudioNotice`, `StudioNoticeCode` and `StudioNoticeDetails`.
  mb-studio's `Engine.export` must read `bytes` from the result at its next
  pin of this SDK.

### Fixed

- Printed Code 39 barcodes now scan. The Code 39 table listed `*`, the start
  and stop character, last, where the standard and the patterns beside it
  put it after the space, so five characters printed another's pattern: `*`
  printed as `%`, `$` as `*`, `/` as `$`, `+` as `/` and `%` as `+`. Every
  Code 39 therefore started and stopped with `%`, and no scanner read one:
  zbar reads none of them, while it reads the SDK's EAN-13, UPC-A and Code
  128. That reached the thermal print, its preview and the PNG and PDF
  exports, in the v5 renderer and the scene alike, in every version: the
  table came with the first v5 renderer in mb-printer-sdk, so mb-studio-sdk
  0.1.0 and every build of `main` before this change have it, and so does
  mb-printer-cli, which pins this SDK, until it moves its pin past this
  change. The table now follows the standard's order, and every Code 39
  starts and stops with `*` and prints each character as the standard draws
  it. A barcode keeps its width, since every Code 39 character is 15
  modules: only the bars inside its first and last character, and inside any
  `$`, `/`, `+` and `%`, move. Data that holds `*` is now refused, as a
  character Code 39 does not have is, with the text `unsupported Code 39
  character * (the start and stop character)`, so `render.barcode` from the
  Studio module and `scene.barcode` from the scene; before, it printed as
  `%`, and with the fixed table it would print a stop inside the barcode.
  `codes/barcode.rs` holds all 44 characters to the standard's table,
  written out in the test, and `tests/barcode_scan.rs` draws Code 39s that
  hold every character but `*`, with EAN-13, UPC-A and Code 128 as controls,
  at 203 and 300 dpi through the projection onto v5 and through the scene:
  it reads the start, the stop and the five characters from the dots, and
  has zbar's `zbarimg` read every barcode's PNG as its data. That scan skips
  where `zbarimg` is not on `PATH` and fails there with
  `MB_STUDIO_REQUIRE_SCAN_TOOLS` set, as CI's `rust-tests` job now sets it
  after installing Ubuntu's `zbar-tools`. `tests/v5_render.rs`,
  `tests/scene_codes.rs` and a new case of `fixtures/engine-errors.json`
  check the refusal.
- This deliberately changes the thermal bytes of every label with a Code
  39, and the records of such labels are written again, each with its own
  switch: the `editor`, `saved` and `v6` rasters of `elements` in
  `tools/convert-v5/fixtures/expected/elements.thermal.json`
  (`UPDATE_THERMAL_RECORDS`; 1,120 more dots each, at the same 719 by 384
  dots), the 33 plan records of `v5/elements`, `golden/codes` and
  `thermal-plan/tape-12mm` in `fixtures/thermal-plan/records.json` whose
  label prints (`UPDATE_THERMAL_PLANS`; each head raster keeps its size),
  the three plans of `v5/elements` in `fixtures/engine-print.json`
  (`UPDATE_ENGINE_PRINT`), the `elements` page and those three records in
  `fixtures/engine-scene.json` (`UPDATE_SCENE_RECORDS`), the `elements`
  page of `fixtures/engine-v6.json` (`UPDATE_ENGINE_V6`), the Code 39's
  modules in `crates/mb-studio-render/fixtures/scene/corpus/elements.json`
  (`UPDATE_SCENES`; 111 modules before and after), and the SHA-256 of the
  `codes` case of `fixtures/wasm/render-goldens.json` and of its copy in
  `crates/mb-studio-render/fixtures/wasm/`. `fixtures/rebaseline-e4.json`
  stays empty: it lists only where the scene prints other dots than the
  projection path, and the two print the fixed Code 39 alike. The PDF
  import's input, `fixtures/pdf-import/render-goldens.pdf`, keeps its
  bytes. No API or error code changes, and EAN-13, UPC-A and Code 128 print
  the same bytes as before. The Studio module goes from 4,837,151 bytes raw
  and 1,397,974 brotli to 4,837,401 and 1,397,990, 250 bytes raw and 16
  brotli more; the PDF module keeps its 3,497,039 bytes raw and 1,328,623
  brotli (CI's `npm run build` of main at a577589 and of this change at
  254b954, each stamped with its commit).

- The v5 renderer draws a rotated element whole (story E3-21b, decisions 17
  and 19 of the E3 stories). It drew a rotated part on a layer the size of
  the canvas and turned it from there, so whatever its unrotated placement
  held beyond the canvas was lost before it was turned. A diagonal line,
  which v6 writes since story E3-52 as a box of no height along the
  diagonal, longer than its box is wide, lost the end nearest the label's
  left or right edge: the 12 by 12 mm review line of E3-52, 0.3 mm wide from
  (2, 2) mm, printed 374 dots from (2.252, 2.377) mm at 203 dpi, where the
  canvas shows it from (1.876, 1.876) mm. A rotated part is now drawn on a
  layer that holds every dot of its ink that can turn onto the canvas: its
  box, grown by the reach of its stroke (open below auto-height text and
  across a barcode or QR code larger than its box), within the canvas dots
  the turn reads, turned back. The review line now prints 390 dots, the dots
  of the same line 1 mm to the right, 8 dots further left, its first row
  from (1.876, 1.876) mm; v5's square brush, 3 dots wide for 0.3 mm, reaches
  one dot further left in the row below, so its ink bounds and its measure
  start at (1.751, 1.876) mm. Three more changes come with it, and each only
  adds dots. The square of canvas dots a part is turned onto, which held the
  circle of its box's diagonal and so cut a wide stroke wherever the part
  was, now holds the circle of its box grown by the stroke's reach, so a
  rotated stroke prints as it does unturned: a line's ends from an outline 4
  to 8 dots wide (0.5 to 1 mm at 203 dpi), by its box, length and angle, a
  triangle outline's corners from 4 dots, and a rectangle outline only when
  it is wider than its box's shorter side; ellipses, fills, text, images and
  codes keep their dots. A point halfway between two dots of the layer goes
  to the dot on the right or below on both sides of the canvas's left and
  top edges, where rounding half away from zero read the canvas's first
  column and row from one half-dot position and every other from two, so a
  rotated part whose drawing starts there prints them: a filled 20 by 2.1 mm
  rectangle at x = 0 turned 90 degrees prints 2,720 dots, as it does 1 mm to
  the right, where it printed 2,703. And the layer, which never holds more
  than the turned image of the canvas however large the part, is refused as
  too large past `ProcessingLimits::max_canvas_pixels`, as the canvas is,
  and charged to `max_total_pixels` by its own pixels, where a whole canvas
  was charged per rotated part: a page whose turned image passes 100 million
  pixels under a part that covers it, such as an A3 page at 600 dpi with a
  background turned 45 degrees, which printed with its corners blank, is
  refused, while that page with four small turned rectangles, refused on the
  budget, now prints. A glyph is still held to the canvas's pixels. The
  measure, drawn as the print is on a canvas that now reaches as far below
  the label as a turned stroke can, gains the same dots, so a fit-content
  length can grow, never shrink. `tests/v5_rotation.rs` checks the review
  line, as v6 and as the v5 it projects to, every element kind turned 30,
  90, 135 and 300 degrees across each edge of a label against the same
  element on a larger label, wide strokes turned a right angle, a huge
  turned element, the errors and measure of a turned part, and the guards of
  decision 19 (auto-height text running on below its box, and a barcode and
  a QR code larger than theirs, keep every dot turned a right angle, out to
  the last rows of the square they are turned onto; the measure reaches that
  square's last row; the total charges the layer to the dot and no canvas
  per part; and a part whose square, or whose ink, cannot reach the label is
  drawn on a one-dot layer and prints nothing). No thermal record, golden or
  fixture changes, and `fixtures/rebaseline-e4.json` stays empty: every
  corpus file, v5 and projected v6, prints and measures the same bytes. The
  Studio module goes from 4,831,036 bytes raw and 1,395,573 brotli to
  4,833,051 and 1,396,278 (`npm run build` from git archives, so with the
  build stamp `unknown`, before and after of main at d1a2b44 and of this
  change); the PDF module keeps its bytes.
- A placed SVG can no longer make a native build read a local file. v5
  parsed placed SVGs with usvg's default options, which read an `<image>`
  or `<feImage>` whose reference has no scheme from the file system; the
  text check before the parse refuses only `http:`, `https:` and `file:`
  references, so mb-printer-cli, or any native caller printing a document
  it did not write, could draw a file of the machine into the print.
  WebAssembly has no file system and was not affected. v5 now parses
  them with the crate-private `safe_svg_options`, which resolves a data
  URL as usvg does and no other reference, for the scene's placed SVGs to
  take too. `tests/v5_svg_references.rs` checks that a path in any form
  draws nothing and reads nothing and that a data URL still draws. No
  output changes: every thermal record, golden and fixture keeps its
  bytes, and `fixtures/rebaseline-e4.json` stays empty. The Studio module
  goes from 3,452,750 bytes raw and 975,737 brotli to 3,452,878 and
  976,489; the PDF module keeps its bytes.
- A font whose WOFF or WOFF2 headers claim more than the limit is now
  refused before it is decompressed, so a small crafted font can no
  longer exhaust memory or stop the module. v5 handed a web font to wuff
  before any size check, and wuff sizes its buffers by the file's own
  headers: a 76-byte WOFF file that claims a 3.75 GiB table made it
  reserve that much, and a small file whose table really inflates past
  the limit was decompressed in full before the check after it refused
  the face. That reached the editor's thermal preview and print in
  WebAssembly, whose memory never shrinks, and mb-printer-cli natively.
  v5 now reads the headers first with the crate-private
  `declared_sfnt_size` that the text layout uses (story E4-09), and
  refuses a face that claims more than
  `ProcessingLimits::max_decoded_resource_bytes` (8 MiB by default) as
  too large, and one whose headers are cut short as unreadable, with the
  errors it already gave; the check after wuff stays.
  `tests/v5_woff.rs` checks that four such files, the E4-09 review's
  among them, are refused without a large allocation, and
  `tests/v5_render.rs` that the fixtures' WOFF and WOFF2 faces still
  render as their TrueType face does. No output changes: every thermal
  record, golden and fixture keeps its bytes, and
  `fixtures/rebaseline-e4.json` stays empty. The Studio module, which now
  carries the header check, goes from 3,453,402 bytes raw and 976,313
  brotli to 3,455,257 and 976,885 (`npm run build` with the build stamp
  `unknown`, before and after); the PDF module keeps its bytes.
- A path's box, which its gradients and patterns are laid out in (story
  E4-06), now reaches the extreme of a quadratic curve drawn as a cubic,
  as an editor that knows only cubics draws one. A cubic's turns along an
  axis were found as `(-b +- sqrt(b^2 - 4ac)) / 2a`, which loses the root
  where `a` is zero but for rounding, as it is for such a curve: the box of
  one fell 2.7 mm short of its extreme. They are now found as `q / a` and
  `c / q`, with `q` taking the square root at `b`'s sign, which subtracts
  no two near numbers; the walk along a path for story E4-13 finds a
  curve's turns the same way. No fixture, record or golden changes.
