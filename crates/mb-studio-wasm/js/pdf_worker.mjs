// SPDX-License-Identifier: AGPL-3.0-or-later
// The Node worker (worker_threads) of the package's wrapper of the PDF module
// (story E3-51): it runs one call in an instance of its own and answers it;
// the wrapper then terminates it.
import { parentPort } from "node:worker_threads";
import * as glue from "../web/mb_studio_pdf.js";
import { runPdfCall } from "../web/pdf_call.js";

parentPort.once("message", (data) => {
  const { answer, transfer } = runPdfCall(glue, data);
  parentPort.postMessage(answer, transfer);
});
