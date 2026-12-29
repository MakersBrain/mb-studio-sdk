<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# PDF import fixtures

The PDF module's tests (story E2-38) read these files. They are this SDK's own
work and are under its licence.

| File | What it is | How it is made |
| --- | --- | --- |
| `vector-a4.pdf` | Two A4 pages laid out on the La Poste L24A grid, with some slots left empty. The pages hold vector paths (rounded boxes with Bézier corners, diagonal strokes), grey fills and base-14 Helvetica and Times-Roman text. | `node fixtures/pdf-import/generate-vector-a4.cjs` writes it. The script uses no library, so it writes the same bytes each time. |
| `render-goldens.pdf` | The six documents of `fixtures/wasm/render-goldens.json` exported as one PDF. | `renderBatchPdf` of the Studio module, given those documents as a JSON array. The module of story E2-38 gave these bytes. Since the ellipse outline fix it exports other bytes for the `shapes` document, whose unfilled ellipse now prints its outline, and since the Code 39 fix for the `codes` document, whose Code 39 now starts and stops with `*`; the file is kept as the import's input. |
| `records.json` | Five imports of the two PDFs: `normalizePdf` at 72, 150 and 203 dpi, and `extractLaPostePdf` for L24A at 203 dpi and L16A at 120 dpi. Each import records the fields of the rasters it gives and the SHA-256 of their grey pixels, 64 rasters in all. | Recorded from the Studio module before E2-38, whose `normalizePdf` and `extractLaPostePdf` returned JSON text. |

`crates/mb-studio-wasm/wasm-node-equivalence.cjs` (`npm run test:wasm-node`)
and `browser-equivalence.html` (`npm run test:wasm-browser`) check that the
PDF module still gives the recorded rasters. `crates/mb-studio-wasm/tests/equivalence.rs`
checks the native functions against `mb_studio_render::v5`.

`UPDATE_PDF_IMPORT=1 npm run test:wasm-node` records the rasters again, this
time from the PDF module. Records written that way show what the PDF module
gives now. They no longer show what the module before E2-38 gave. Use the
switch only for a change that is meant to change import results, and say so
in the changelog.
