<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
# PDF bombs

Story E3-51's tests read these PDFs. Each is under 64 KiB and would take the
PDF module past its 512 MiB of memory, or near it, if the module read it
whole. They are this SDK's own work and are under its licence.

- The files named `b01` to `b13` and `t01` are the PDFs of the review of
  story E3-05 and of the first design of story E3-51, copied as the review
  made them. The files named `bypass-` are the review's second versions of
  `b03`, `b03b` and `b13`, built to get past that first design; the review
  named them as the first ones, in a folder of their own.
- `generate.cjs` writes the others (`node fixtures/pdf-bombs/generate.cjs`).
  The script uses Node's zlib alone, so it writes the same bytes each time.

The module runs out of memory in three ways, and the refused files reach
each: most make it abort, a trap the wrapper reads as memory; the JPEGs of
65,535 by 65,535 pixels (`b08` and `jpeg-65535.pdf`) ask a collection for
more than the module can address (a "capacity overflow" panic); and `jpeg-smask-5400x7600.pdf`, a
uniform grey JPEG with a soft mask of its size, makes hayro's image scaler
panic on an allocation that failed, which the module answers as memory only
because its allocator noted the failure (`src/wasm/alloc_watch.rs`).

`bombs.json` names each file with where it comes from, what it holds and
whether the package's wrapper of the PDF module refuses it (`refused`).

`crates/mb-studio-wasm/wasm-node-pdf-bounds.mjs` (`npm run test:wasm-node`)
and `crates/mb-studio-wasm/browser-pdf.html` (`npm run test:wasm-browser`)
run every file through each of the four functions of
`@makersbrain/studio-sdk/pdf`:

- each answers within 5 seconds;
- a file whose `refused` is true rejects with `pdf.too_large` and
  `details.limit` `"memory"` from each function;
- any other is read within the module's memory, and answers as any PDF
  does: with its pages, or with the error of what it lacks, such as
  `laposte.not_a4` for a page that is not A4;
- the next call imports a PDF as before.

In Node the test also measures how much the process grows, at most the
module's 512 MiB and the memory of the worker the call runs in.
