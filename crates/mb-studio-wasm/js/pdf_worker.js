// SPDX-License-Identifier: AGPL-3.0-or-later
// The browser worker of the package's wrapper of the PDF module (story E3-51):
// it runs one call in an instance of its own and answers it; the wrapper then
// terminates it. A host whose bundler must see the worker starts it itself,
// as `new Worker(new URL("@makersbrain/studio-sdk/pdf/worker", import.meta.url),
// {type: "module"})`, and gives that to `createPdfImporter`'s `startWorker`.
import * as glue from "./mb_studio_pdf.js";
import { runPdfCall } from "./pdf_call.js";

self.addEventListener(
  "message",
  ({ data }) => {
    const { answer, transfer } = runPdfCall(glue, data);
    self.postMessage(answer, transfer);
  },
  { once: true },
);
