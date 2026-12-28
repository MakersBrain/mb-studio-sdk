// SPDX-License-Identifier: AGPL-3.0-or-later
// One call of the PDF module in a fresh instance of it, for the workers of the
// package's wrapper of the module (pdf_host.js, story E3-51). The worker of
// each environment (pdf_worker.js in a browser, ../node/pdf_worker.mjs in
// Node) passes the module's glue and the message it got, and posts the answer
// this returns with its transfer list.

/** The functions a worker runs: the four exports of the PDF module. */
export const PDF_CALLS = ["normalizePdf", "extractLaPostePdf", "importPdf", "importLaPoste"];

/** Whether a value is a wire error the module threw: version 1, with a code. */
const isWireError = (value) =>
  value !== null && typeof value === "object" && value.version === 1 && typeof value.code === "string";

/** Puts the buffer of every Uint8Array in a result in `transfer`, each once. */
function collectBuffers(value, transfer) {
  if (value instanceof Uint8Array) {
    if (!transfer.includes(value.buffer)) transfer.push(value.buffer);
  } else if (Array.isArray(value)) {
    for (const item of value) collectBuffers(item, transfer);
  } else if (value !== null && typeof value === "object") {
    for (const item of Object.values(value)) collectBuffers(item, transfer);
  }
}

/**
 * Instantiates `module` with `glue` and runs `call` on `args`, once. The
 * answer is `{kind: "value", value}` with the result, whose buffers are in
 * `transfer`; `{kind: "error", error}` with the wire error the module threw;
 * `{kind: "trap", memory}` for a WebAssembly trap or an engine fault such as a
 * stack overflow, `memory` true for the trap of an allocation that failed (an
 * `unreachable` trap: the module's panics throw wire errors instead, so an
 * abort is all that reaches one); or `{kind: "thrown", name, message}` for
 * any other exception, such as the TypeError of an argument of the wrong type.
 */
export function runPdfCall(glue, message) {
  const { module, call, args } = message ?? {};
  if (!PDF_CALLS.includes(call) || !Array.isArray(args)) {
    return { answer: { kind: "thrown", name: "TypeError", message: "not a call of the PDF module" }, transfer: [] };
  }
  try {
    glue.initSync({ module });
    const value = glue[call](...args);
    const transfer = [];
    collectBuffers(value, transfer);
    return { answer: { kind: "value", value }, transfer };
  } catch (error) {
    if (isWireError(error)) return { answer: { kind: "error", error }, transfer: [] };
    if (error instanceof WebAssembly.RuntimeError) {
      return { answer: { kind: "trap", memory: /unreachable/i.test(String(error.message)) }, transfer: [] };
    }
    // An engine's fault: a stack overflow is a RangeError in V8 and
    // JavaScriptCore, and an InternalError ("too much recursion") in Firefox.
    if (error instanceof RangeError || error?.name === "InternalError") {
      return { answer: { kind: "trap", memory: false }, transfer: [] };
    }
    return {
      answer: { kind: "thrown", name: String(error?.name ?? "Error"), message: String(error?.message ?? error) },
      transfer: [],
    };
  }
}
