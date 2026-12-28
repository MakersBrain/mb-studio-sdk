// SPDX-License-Identifier: AGPL-3.0-or-later
// @makersbrain/studio-sdk/pdf in a browser (story E3-51): the PDF module's
// four functions, each run in a module worker of its own that is terminated
// once the call is answered, within the module's memory and the time limit
// (pdf_host.js). `createPdfImporter` takes the compiled module and the way to
// start the worker where the host makes them itself.
import { PDF_INPUT_BYTES, PDF_MEMORY_BYTES, PDF_TIME_MS, defaultFunctions, makeImporter } from "./pdf_host.js";

export { PDF_INPUT_BYTES, PDF_MEMORY_BYTES, PDF_TIME_MS };

/** Compiles the module beside this file, while it downloads where the server serves it as application/wasm. */
async function loadModule() {
  const url = new URL("./mb_studio_pdf_bg.wasm", import.meta.url);
  const response = await fetch(url);
  if (!response.ok) throw new Error(`The PDF module did not load: HTTP ${response.status}.`);
  if (typeof WebAssembly.compileStreaming === "function" && response.headers.get("Content-Type") === "application/wasm") {
    return WebAssembly.compileStreaming(response);
  }
  return WebAssembly.compile(await response.arrayBuffer());
}

const browser = {
  startWorker: () => new Worker(new URL("./pdf_worker.js", import.meta.url), { type: "module" }),
  loadModule,
};

export function createPdfImporter(options) {
  return makeImporter(browser, options);
}

export const { normalizePdf, extractLaPostePdf, importPdf, importLaPoste } = defaultFunctions(() =>
  createPdfImporter(),
);
