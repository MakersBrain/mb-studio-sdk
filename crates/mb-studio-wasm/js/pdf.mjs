// SPDX-License-Identifier: AGPL-3.0-or-later
// @makersbrain/studio-sdk/pdf in Node (story E3-51): the PDF module's four
// functions, each run in a worker thread of its own that is terminated once
// the call is answered, within the module's memory and the time limit
// (../web/pdf_host.js).
import { readFile } from "node:fs/promises";
import { Worker } from "node:worker_threads";
import { PDF_INPUT_BYTES, PDF_MEMORY_BYTES, PDF_TIME_MS, defaultFunctions, makeImporter } from "../web/pdf_host.js";

export { PDF_INPUT_BYTES, PDF_MEMORY_BYTES, PDF_TIME_MS };

const node = {
  startWorker: () => new Worker(new URL("./pdf_worker.mjs", import.meta.url)),
  loadModule: async () => WebAssembly.compile(await readFile(new URL("../web/mb_studio_pdf_bg.wasm", import.meta.url))),
};

export function createPdfImporter(options) {
  return makeImporter(node, options);
}

export const { normalizePdf, extractLaPostePdf, importPdf, importLaPoste } = defaultFunctions(() =>
  createPdfImporter(),
);
